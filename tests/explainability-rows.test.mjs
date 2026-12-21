import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { explainabilityRow } from "../src/explainability-rows.mjs";
import { getProgressEntries } from "../src/agent-progress.mjs";

test("a reported plan shows its task and percentage once, without the activity detail", () => {
  assert.deepEqual(explainabilityRow("Run acceptance", 50, { label: "Running tests", detail: "LOG" }, "Thinking"),
    { label: "Run acceptance", colorLabel: "Running tests", percent: 50, detail: undefined });
});
test("zero percent is still a reported plan", () => {
  assert.equal(explainabilityRow("Start", 0, { label: "Reading" }, "Thinking").percent, 0);
});
test("without a plan the activity label and detail show with no percentage", () => {
  assert.deepEqual(explainabilityRow("Running tests", null, { label: "Running tests", detail: "LOG" }, "Thinking"),
    { label: "Running tests", colorLabel: "Running tests", percent: null, detail: "LOG" });
});
test("no activity falls back to the given word", () => {
  assert.deepEqual(explainabilityRow(undefined, null, undefined, "Working"),
    { label: "Working", colorLabel: "Working", percent: null, detail: undefined });
});
test("row color follows the activity label even when the plan task is shown", () => {
  assert.equal(explainabilityRow("Write release notes", 75, { label: "Editing the layout" }, "Thinking").colorLabel, "Editing the layout");
});
test("a new activity replaces the same running AI's previous row and finished workers disappear", () => {
  const turn = { conversation: "chat", state: "running", agents: ["gpt", "claude", "gemini", "grok"] };
  const activity = (agent, label, extra = {}) => ({ conversation: "chat", agent, kind: "tool", label, ...extra });
  const activities = {
    gpt: activity("gpt", "Reading", { detail: "src/App.tsx" }),
    claude: activity("claude", "Editing"),
    gemini: activity("gemini", "Thinking"),
    grok: activity("grok", "Reviewing"),
  };
  const rows = (snapshot, state = turn) => getProgressEntries("chat", state, snapshot).map(({ id, task, percent, activity }) => ({
    id, ...explainabilityRow(task, percent, activity, "Thinking"),
  }));
  assert.equal(rows(activities).length, 4, "every active worker has a visible row");
  const updated = { ...activities, gpt: activity("gpt", "Running tests", { progress: { completed: 1, total: 2, current_task: "Verify current change" } }) };
  assert.deepEqual(rows(updated).map(({ id, label, percent }) => [id, label, percent]), [
    ["gpt", "Verify current change", 50], ["claude", "Editing", null],
    ["gemini", "Thinking", null], ["grok", "Reviewing", null],
  ]);
  assert.equal(rows({ ...updated, claude: activity("claude", "Done", { kind: "completed" }) }).length, 3);
  assert.deepEqual(rows(updated, { ...turn, state: "idle" }), []);
});

test("the panel renders current snapshots directly with stable conversation-scoped keys", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  assert.match(app, /\{activityLines\.map\(\(activity\)/);
  assert.match(app, /key=\{`\$\{current\}:\$\{activity\.key\}`\}/);
  assert.doesNotMatch(app, /activityFeed|shownActivityLines|activityListRef|onActivityScroll/);
});
