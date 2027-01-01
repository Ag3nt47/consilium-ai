import test from "node:test";
import assert from "node:assert/strict";
import { nextServiceSelection, scanIsCurrent } from "../src/custom-ai-form.mjs";

test("changing the custom AI endpoint resets the preset and marks destination state changed", () => {
  assert.deepEqual(
    nextServiceSelection({ url: "http://localhost:11434/v1", local: true, preset: 0 }, "https://api.example.test/v1", false),
    { url: "https://api.example.test/v1", local: false, preset: -1, changed: true },
  );
});

test("selecting a preset keeps that preset while replacing a destination", () => {
  assert.deepEqual(
    nextServiceSelection({ url: "", local: false, preset: -1 }, "http://localhost:11434/v1", true, 0),
    { url: "http://localhost:11434/v1", local: true, preset: 0, changed: true },
  );
});

test("unchanged service selection does not discard its discovered models", () => {
  assert.deepEqual(
    nextServiceSelection({ url: "https://api.example.test/v1", local: false, preset: 8 }, "https://api.example.test/v1", false),
    { url: "https://api.example.test/v1", local: false, preset: 8, changed: false },
  );
});

test("late probe results are rejected after the scan generation changes", () => {
  assert.equal(scanIsCurrent(3, 3), true);
  assert.equal(scanIsCurrent(3, 4), false);
});
