import { test } from "node:test";
import assert from "node:assert/strict";
import { explainabilityRow } from "../src/explainability-rows.mjs";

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
import {
  createExplainabilityFeed,
  cycleWindow,
  nextExplainabilityFeed,
} from "../src/explainability-rows.mjs";

test("three or fewer rows all show", () => {
  assert.deepEqual(cycleWindow(["a", "b", "c"], 6, 3), ["a", "b", "c"]);
});

test("more than three rows page through every AI without repeats in a window", () => {
  const rows = ["a", "b", "c", "d", "e"];
  assert.deepEqual(cycleWindow(rows, 0, 3), ["a", "b", "c"]);
  assert.deepEqual(cycleWindow(rows, 3, 3), ["d", "e", "a"]);
  assert.deepEqual(cycleWindow(rows, 6, 3), ["b", "c", "d"]);
  for (let start = 0; start < 15; start += 3) {
    assert.equal(new Set(cycleWindow(rows, start, 3)).size, 3);
  }
});

test("rolling explainability feed appends new tasks, updates percentages in place, and clears when idle", () => {
  const makeRow = (key, name, label, detail, percent = null, color = "#38bdf8") => ({
    key,
    name,
    nameColor: "var(--c-" + key + ")",
    kind: "coding",
    label,
    colorLabel: label,
    percent,
    detail,
    group: { color },
  });

  let feed = createExplainabilityFeed();
  feed = nextExplainabilityFeed(feed, [
    makeRow("claude", "Claude", "Thinking", undefined, null),
    makeRow("gemini", "Gemini", "Reading", "src/App.tsx", null),
  ], true);
  assert.equal(feed.entries.length, 2);
  assert.deepEqual(feed.entries.map((e) => e.description), ["Thinking", "Reading · src/App.tsx"]);

  // Replacing a placeholder drops the stale "Thinking" row and appends the real task at the bottom.
  feed = nextExplainabilityFeed(feed, [
    makeRow("claude", "Claude", "Editing layout", undefined, 25),
    makeRow("gemini", "Gemini", "Reading", "src/App.tsx", null),
  ], true);
  assert.deepEqual(feed.entries.map((e) => `${e.name}: ${e.description}`), [
    "Gemini: Reading · src/App.tsx",
    "Claude: Editing layout",
  ]);
  const claudeFirstKey = feed.entries[1].entryKey;

  // Percentage ticks on the same task update in place without adding a duplicate row.
  feed = nextExplainabilityFeed(feed, [
    makeRow("claude", "Claude", "Editing layout", undefined, 50),
    makeRow("gemini", "Gemini", "Reading", "src/App.tsx", null),
  ], true);
  assert.equal(feed.entries.length, 2);
  assert.equal(feed.entries[1].entryKey, claudeFirstKey);
  assert.equal(feed.entries[1].percent, 50);

  // An identical snapshot returns the exact same state object.
  assert.equal(nextExplainabilityFeed(feed, [
    makeRow("claude", "Claude", "Editing layout", undefined, 50),
    makeRow("gemini", "Gemini", "Reading", "src/App.tsx", null),
  ], true), feed);

  // A new task explainability for an AI appends at the bottom so earlier entries scroll up.
  feed = nextExplainabilityFeed(feed, [
    makeRow("claude", "Claude", "Running tests", "npm test", null),
    makeRow("gemini", "Gemini", "Verifying build", undefined, null),
    makeRow("gpt", "ChatGPT", "Reviewing diff", undefined, null),
  ], true, 4);
  assert.equal(feed.entries.length, 4);
  assert.deepEqual(feed.entries.map((e) => `${e.name}: ${e.description}`), [
    "Claude: Editing layout",
    "Claude: Running tests · npm test",
    "Gemini: Verifying build",
    "ChatGPT: Reviewing diff",
  ]);

  // Idle turn clears the feed cleanly.
  feed = nextExplainabilityFeed(feed, [], false);
  assert.equal(feed.entries.length, 0);
});