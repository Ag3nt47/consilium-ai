import { test } from "node:test";
import assert from "node:assert/strict";
import { handledCommands, unknownOutcomeNote } from "../src/command-state.mjs";

test("an exact completed cloud denial closes the original box, but authorization does not", () => {
  const receipt = { item: { event_id: "event-1", index: 0, kind: "command" }, action: "deny", completed: true };
  const event = { sender: "consilium", kind: "system", text: "Cloud review outcome: " + JSON.stringify(receipt) };
  assert.equal(handledCommands([event]).get("event-1#0"), "denied");
  assert.equal(handledCommands([{ ...event, sender: "gpt" }]).has("event-1#0"), false);
  assert.equal(handledCommands([{ ...event, via: "Mac" }]).has("event-1#0"), false);
  assert.equal(handledCommands([{ ...event, text: "Cloud review outcome: " + JSON.stringify({ ...receipt, action: "edit", completed: false }) }]).has("event-1#0"), false);
});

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

test("a denied peer command retains its actual receipt when it arrives under a mirror ID", () => {
  const command = { id: "mirror-id", sender: "qwen", kind: "message", text: "", via: "Mac", source_event: "ev:mac/original-id" };
  const denial = { sender: "human", kind: "message", text: "Denied command from Qwen. (command ref original-id#0)" };
  assert.equal(handledCommands([denial, command]).get("mirror-id#0"), "denied");
  assert.equal(handledCommands([command, denial]).get("mirror-id#0"), "denied");
  assert.equal(handledCommands([command, denial]).has("mirror-id#1"), false);
});

test("an ambiguous legacy peer command reference cannot dismiss a different peer's card", () => {
  const one = { id: "mirror-a", sender: "qwen", kind: "message", text: "", via: "Mac", source_event: "ev:mac/original-id" };
  const two = { ...one, id: "mirror-b", via: "Other", source_event: "ev:other/original-id" };
  const ambiguous = { sender: "human", kind: "message", text: "Denied command. (command ref original-id#0)" };
  assert.equal(handledCommands([one, two, ambiguous]).has("mirror-a#0"), false);
  assert.equal(handledCommands([one, two, ambiguous]).has("mirror-b#0"), false);
  const exact = { ...ambiguous, text: "Denied command. (command ref ev:mac/original-id#0)" };
  assert.equal(handledCommands([one, two, exact]).get("mirror-a#0"), "denied");
  assert.equal(handledCommands([one, two, exact]).has("mirror-b#0"), false);
});

test("a linked cloud command denial requires the exact canonical source and original script", () => {
  const source = { id: "mirror-command", sender: "qwen", kind: "message", text: "```powershell\nGet-Date\n```", via: "Mac", source_event: "ev:mac/command" };
  const proof = (quote, action = "deny") => ({ sender: "consilium", kind: "system", via: "Mac", source_event: "ev:mac/receipt",
    text: "Peer cloud review outcome: " + JSON.stringify({ invitation: "review", item: { event_id: source.source_event, index: 0,
      kind: "command", digest: "a".repeat(64), sender: "qwen" }, reviewer: "claude", action, completed: true, quote }) });
  const commandQuote = (_, index) => index === 0 ? "powershell\nGet-Date" : null;
  assert.equal(handledCommands([proof("powershell\nGet-Date"), source], commandQuote).get("mirror-command#0"), "denied");
  assert.equal(handledCommands([source, proof("powershell\nGet-Item")], commandQuote).has("mirror-command#0"), false);
  assert.equal(handledCommands([source, proof("powershell\nGet-Date", "approve")], commandQuote).has("mirror-command#0"), false);
});
