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
import { cycleWindow } from "../src/explainability-rows.mjs";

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