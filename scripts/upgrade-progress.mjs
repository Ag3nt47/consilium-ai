import { readFileSync } from "node:fs";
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
