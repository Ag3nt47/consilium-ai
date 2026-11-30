import { test } from "node:test";
import assert from "node:assert/strict";
import { handledCommands, unknownOutcomeNote } from "../src/command-state.mjs";

const key = "event-1#0";
const note = unknownOutcomeNote("event-1", 0);
const unknown = { sender: "consilium", kind: "system", text: note };

test("an authenticated exact note produces unknown", () => {
  assert.equal(handledCommands([unknown]).get(key), "unknown");
});

test("quoted, malformed and wrong-kind notes cannot handle a box", () => {
  const variants = [
    { ...unknown, sender: "claude" },
    { ...unknown, kind: "message" },
    { ...unknown, text: " " + note },
    { ...unknown, text: note + "\n" },
    { ...unknown, text: note + " extra" },
    { ...unknown, text: "Auto-run catch-up: ref event-1#0" },
    { ...unknown, text: unknownOutcomeNote("event-1", 1) },
  ];
  for (const event of variants) assert.equal(handledCommands([event]).has(key), false);
});

test("saved results outrank unknown regardless of event order", () => {
  for (const state of ["ran", "denied"]) {
    const result = {
      sender: "human",
      kind: "message",
      text: (state === "denied" ? "Denied command" : "Ran command") + "\n(command ref event-1#0)",
    };
    for (const events of [[unknown, result], [result, unknown], [unknown, result, unknown]]) {
      assert.equal(handledCommands(events).get(key), state);
    }
  }
});

test("a saved timeout report with empty output remains ran", () => {
  const result = {
    sender: "human", kind: "message",
    text: "Ran command (stopped after 10 minutes without finishing):\n(no output)\n(command ref event-1#0)",
  };
  assert.equal(handledCommands([result, unknown]).get(key), "ran");
});

test("repeated notes preserve one unknown entry", () => {
  const states = handledCommands([unknown, unknown]);
  assert.equal(states.size, 1);
  assert.equal(states.get(key), "unknown");
});
