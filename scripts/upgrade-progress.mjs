import { readFileSync, writeFileSync } from "node:fs";
import { parseUpgradeProgress, parseUpgradeFollowUps, parseUpgradeReviews, upgradeTotals } from "../src/upgrade-progress.mjs";

const ledger = readFileSync(new URL("../docs/UPGRADE_STATUS.md", import.meta.url), "utf8");
console.log("| Document | Verified complete | In progress | Excluded |");
console.log("|---|---:|---:|---:|");
const plans = parseUpgradeProgress(ledger);
for (const { number, title, done, total, active, excluded, percentage, activePercentage } of plans) {
  console.log(`| ${number}. ${title} | ${percentage}% (${done}/${total}) | ${activePercentage}% (${active}/${total}) | ${excluded} |`);
}

function summary(label, sections) {
  const { total, verified, partial, building, next, later } = upgradeTotals(sections);
  console.log(`
${label} — ${verified}/${total} complete, ${total - verified} left (${partial} partly verified, ${building} in progress, ${next} next, ${later} later).`);
}
summary("Upgrade plans", plans);
const followUps = parseUpgradeFollowUps(ledger).filter((row) => row.status !== "Excluded");
console.log(`Follow-ups — ${followUps.filter((row) => row.status !== "Verified").length} of ${followUps.length} left.`);
summary("Older reviews (may overlap upgrade plans)", parseUpgradeReviews(ledger));

// Keep the app, command line and project page on the same ledger. Later work
// counts as remaining even when the Settings progress bar excludes it from active.
if (process.argv.includes("--write-readme") || process.argv.includes("--check-readme")) {
  const file = new URL("../README.md", import.meta.url);
  const readme = readFileSync(file, "utf8");
  const start = "<!-- upgrade-progress:start -->", end = "<!-- upgrade-progress:end -->";
  if (readme.split(start).length !== 2 || readme.split(end).length !== 2 || readme.indexOf(end) < readme.indexOf(start)) {
    throw new Error("Expected one marked upgrade progress section in README.md");
  }
  const { total, verified, partial, building, next, later } = upgradeTotals(plans);
  const section = [
    start,
    `The [Settings upgrade list](docs/UPGRADE_STATUS.md) has **${verified} of ${total} items verified**. The ${total - verified} remaining include ${partial} partly verified, ${building} in progress, ${next} next and ${later} deferred. Excluded items do not count toward the total.`,
    "",
    "| Plan | Verified | Remaining | Excluded |",
    "|---|---:|---:|---:|",
    ...plans.map((plan) => `| ${plan.number}. ${plan.title.replace(/\.docx$/i, "").replaceAll("|", "\\|")} | ${plan.percentage}% (${plan.done}/${plan.total}) | ${plan.total - plan.done} | ${plan.excluded} |`),
    end,
  ].join(readme.includes("\r\n") ? "\r\n" : "\n");
  const updated = readme.slice(0, readme.indexOf(start)) + section + readme.slice(readme.indexOf(end) + end.length);
  if (updated !== readme) {
    if (process.argv.includes("--check-readme")) throw new Error("Run node scripts/upgrade-progress.mjs --write-readme to update the README.");
    writeFileSync(file, updated);
  }
}
