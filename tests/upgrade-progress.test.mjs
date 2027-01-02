import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseUpgradeFollowUps, parseUpgradeProgress, parseUpgradeReviews, upgradeTaskTitle, upgradeQueue, upgradeTotals } from "../src/upgrade-progress.mjs";

function documentSection(number, status = "✅") {
  return `## Document ${number}: Blueprint ${number}\n\n| Item | Status | Notes |\n|---|---|---|\n| Example | ${status} | |\n`;
}

const requiredNumbers = [1, 2, 3, 4, 5, 6, 7];

test("Settings shows follow-ups separately without changing document totals or rendering notes", () => {
  const docs = requiredNumbers.map((n) => documentSection(n)).join("\n");
  const ledger = docs + [
    "## Next steps found while building (2026-12-30)",
    "| Item | Status | Notes |", "|---|---|---|",
    "| Worker recovery | 🟡 | Unverified on other devices |",
    "| Board reads | ✅ | See test results |",
    "## Other work", "| Another task | ⏭ | |",
  ].join("\r\n");
  assert.deepEqual(parseUpgradeFollowUps(docs), []);
  assert.deepEqual(parseUpgradeFollowUps(ledger), [
    { title: "Worker recovery", status: "Partly verified" },
    { title: "Board reads", status: "Verified" },
  ]);
  assert.deepEqual(parseUpgradeProgress(ledger), parseUpgradeProgress(docs));
});

test("the upgrade ledger keeps every required document while allowing additional sections", () => {
  const ledger = readFileSync(new URL("../docs/UPGRADE_STATUS.md", import.meta.url), "utf8");
  const documents = parseUpgradeProgress(ledger);
  for (const number of requiredNumbers) {
    assert.ok(documents.some((document) => document.number === String(number)));
  }
  assert.deepEqual(parseUpgradeProgress(ledger + "\n" + documentSection(100)), [
    ...documents,
    { number: "100", title: "Blueprint 100", done: 1, total: 1, active: 0, excluded: 0, remaining: [], percentage: 100, activePercentage: 0 },
  ]);
});

test("remaining tasks list every unfinished feasible row in order and omit private notes", () => {
  const ledger = requiredNumbers.map((n) => documentSection(n)).join("\n") + [
    "| Started | 🔨 | work log |", "| Trial | 🟡 | device notes |", "| Soon | ⏭ | |",
    "| Future | 🕓 | |", "| Dropped | ⛔ | |", "## Other", "| Ignored | 🔨 | |",
  ].join("\r\n");
  const docs = parseUpgradeProgress(ledger);
  for (const doc of docs) assert.equal(doc.remaining.length, doc.total - doc.done);
  assert.deepEqual(docs.at(-1).remaining, [
    { title: "Started", status: "In progress" }, { title: "Trial", status: "Partly verified" },
    { title: "Soon", status: "Next" }, { title: "Future", status: "Later" },
  ]);
  assert.equal(docs.at(-1).active, 2);
});

test("additional documents cannot replace missing required sections", () => {
  for (const missing of requiredNumbers) {
    const ledger = requiredNumbers.filter((number) => number !== missing).map((number) => documentSection(number)).join("\n");
    assert.throws(() => parseUpgradeProgress(ledger + "\n" + documentSection(8)), /required document sections 1 through 7/);
  }
});

test("required and additional documents must each have a feasible item", () => {
  const ledger = requiredNumbers.map((number) => documentSection(number)).join("\n");
  assert.throws(() => parseUpgradeProgress(ledger + "\n" + documentSection(8, "⛔")), /at least one feasible item each/);
  const noFeasibleRequired = requiredNumbers.map((number) => documentSection(number, number === 7 ? "⛔" : "✅")).join("\n");
  assert.throws(() => parseUpgradeProgress(noFeasibleRequired), /at least one feasible item each/);
});

test("the self-maintenance and local continuation plan is bundled in global Settings", () => {
  const ledger = readFileSync(new URL("../docs/UPGRADE_STATUS.md", import.meta.url), "utf8");
  const plan = readFileSync(new URL("../docs/SELF_MAINTENANCE_PLAN.md", import.meta.url), "utf8");
  const ui = readFileSync(new URL("../src/UpgradeProgress.tsx", import.meta.url), "utf8");
  assert.match(ledger, /Phase 26: Consilium self-improvement\s*\|\s*🟡[^\n]*SELF_MAINTENANCE_PLAN\.md/);
  assert.match(plan, /Status: the first part is built[\s\S]*Not built, or not shown to work yet/);
  assert.match(plan, /without waiting for a human message/);
  assert.match(plan, /cloud usage limits are reached/);
  assert.match(plan, /durable checkpoint/);
  assert.match(ui, /SELF_MAINTENANCE_PLAN\.md\?raw/);
  assert.match(ui, /Partly built · Autonomous self-maintenance and local continuation/);
});

test("Settings separates unfinished work and uses stable, unique board titles that fit without truncation", () => {
  const ledger = readFileSync(new URL("../docs/UPGRADE_STATUS.md", import.meta.url), "utf8");
  const docs = parseUpgradeProgress(ledger);
  const totals = upgradeTotals(docs);
  const rows = docs.flatMap((doc) => upgradeQueue(doc, []));
  assert.equal(rows.length, totals.partial + totals.building + totals.next + totals.later);
  assert.equal(rows.length + totals.verified, totals.total);
  assert.ok(rows.every(({ key }) => key && [...key].length <= 140 && !/[\r\n]/.test(key)));
  assert.equal(new Set(rows.map(({ key }) => key.toLowerCase())).size, rows.length);
  assert.equal(upgradeTaskTitle("1", "x".repeat(141)), null);
});

test("board links respect the document, preserve previously claimed tasks and never promote a row to verified", () => {
  const docs = parseUpgradeProgress(requiredNumbers.map((n) => documentSection(n, "🔨")).join("\n"));
  const board = [{ id: 42, title: upgradeTaskTitle("1", "EXAMPLE"), status: "done" }];
  assert.equal(upgradeQueue(docs[0], board)[0].task.id, 42);
  assert.equal(upgradeQueue(docs[1], board)[0].task, undefined);
  assert.equal(upgradeQueue(docs[1], [{ title: "example", owner: "test" }])[0].task.owner, "test");
  assert.equal(upgradeTotals(docs).verified, 0);
  assert.equal(upgradeTotals(docs).building, 7);
});

test("older review checks stay separate, retain stable names and never forward private notes", () => {
  const review = "## Rule books for local AIs\n| Item | State | Note |\n|---|---|---|\n| Ask before sending | 🟡 | private memo |\n| Removed | Retired | |\n| Done | ✅ | |\n";
  const ledger = requiredNumbers.map((n) => documentSection(n)).join("\n") + review +
    "## Other\n| Ignored | 🟡 | |\n## Next steps found while building\n| Follow-up | 🟡 | |\n";
  const sections = parseUpgradeReviews(ledger);
  assert.equal(sections.length, 1);
  assert.equal(sections[0].total, 2);
  assert.equal(sections[0].excluded, 1);
  assert.equal(sections[0].done, 1);
  assert.deepEqual(sections[0].remaining, [{ title: "Ask before sending", status: "Partly verified" }]);
  const key = "Consilium · Rule books · Ask before sending";
  assert.equal(upgradeQueue(sections[0], [{ title: key, id: 42 }])[0].task.id, 42);
  assert.equal(upgradeTotals(parseUpgradeProgress(ledger)).total, 7);
  assert.equal(parseUpgradeFollowUps(ledger).length, 1);
  assert.throws(() => parseUpgradeReviews(review + review), /Repeated document/);
});

test("all open review entries are stageable without colliding with document entries", () => {
  const ledger = readFileSync(new URL("../docs/UPGRADE_STATUS.md", import.meta.url), "utf8");
  const reviews = parseUpgradeReviews(ledger);
  assert.equal(reviews.length, 7);
  const all = [...parseUpgradeProgress(ledger), ...reviews];
  const ids = all.flatMap((doc) => upgradeQueue(doc, []).map(({ key }) => key?.toLowerCase()));
  assert.ok(ids.every((key) => key && [...key].length <= 140));
  assert.equal(new Set(ids).size, ids.length);
  const signal = all.find((doc) => doc.number === "2").remaining.find((item) => item.title.startsWith("Signal phone bridge"));
  assert.equal(signal?.status, "Partly verified", "phone approval still needs a real round trip");
});

test("Settings makes open follow-ups stageable with the same stable board keys as document tasks", () => {
  const ledger = requiredNumbers.map((n) => documentSection(n)).join("\n") + [
    "## Next steps found while building (2026-12-31)",
    "| Item | Status | Notes |", "|---|---|---|",
    "| HUD retry | 🟡 | needs a desktop trial |",
    "| Provider contract | ✅ | verified in tests |",
    "| Tool Center | ⏭ | signed release evidence remains |",
  ].join("\n");
  const followUps = parseUpgradeFollowUps(ledger);
  const open = followUps.filter(({ status }) => status !== "Verified" && status !== "Excluded");
  const plan = { number: "follow-ups", title: "Follow-up tasks", remaining: open };
  const rows = upgradeQueue(plan, []);
  assert.deepEqual(rows.map(({ title, status }) => ({ title, status })), [
    { title: "HUD retry", status: "Partly verified" },
    { title: "Tool Center", status: "Next" },
  ]);
  assert.deepEqual(rows.map(({ key }) => key), [
    "Consilium · follow-ups · HUD retry",
    "Consilium · follow-ups · Tool Center",
  ]);
  const ui = readFileSync(new URL("../src/UpgradeProgress.tsx", import.meta.url), "utf8");
  assert.match(ui, /const followUpDocument =/);
  assert.match(ui, /<UpgradeQueue doc={followUpDocument} conversation={conversation} \/>/);
  assert.doesNotMatch(ui, /followUps\.map\(/);
});

test("Settings recognizes board titles after native task staging trims edge backticks", () => {
  const title = "Hand-drawn 2D cards: `drawings` and `anime`";
  const doc = { number: "Reliability", remaining: [{ title, status: "Partly verified" }] };
  // tasks.rs clean() strips the final backtick from the whole prefixed board title.
  const staged = { id: 17, title: "Consilium · Reliability · Hand-drawn 2D cards: `drawings` and `anime" };
  const legacy = { id: 18, title: "Hand-drawn 2D cards: `drawings` and `anime" };
  const [row] = upgradeQueue(doc, [legacy, staged]);
  assert.equal(row.task, staged);
  assert.equal(row.title, title);
  assert.equal(row.status, "Partly verified");
  assert.equal(upgradeQueue(doc, [legacy])[0].task, legacy);
  assert.equal(upgradeQueue({ ...doc, number: "Other" }, [staged])[0].task, undefined);
  assert.equal(upgradeQueue(doc, [{ title: staged.title.replaceAll("`", "") }])[0].task, undefined);
});
