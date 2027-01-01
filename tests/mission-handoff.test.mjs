import { test } from "node:test";
import assert from "node:assert/strict";
import { handoffDraft, sameProjectChats } from "../src/mission-handoff.mjs";
import { conditionsOf } from "../src/mission.mjs";

const conditions = ["1. Keep this number", "The guide exists", "Test the build", "Review errors"];
const sample = {
  state: "gaps", goal: "Ship the guide", done_when: conditions,
  report: { files: 5, commands_failed: 1, gaps: ["UNTRUSTED"], conditions: ["command", "file", "stated", "missing"].map((kind, i) =>
    ({ text: conditions[i], proof: { kind, command: "UNTRUSTED", text: "UNTRUSTED", why: "UNTRUSTED" } })) },
};

test("handoff takes only original requirements and counts of matching evidence, never permission or output", () => {
  const draft = handoffDraft(sample);
  assert.deepEqual(draft.evidence, [1, 2]);
  assert.deepEqual(conditionsOf(draft.conditions), conditions);
  assert.doesNotMatch(JSON.stringify(draft), /UNTRUSTED/);
  assert.match(draft.goal, /recheck every condition/);
  assert.deepEqual(handoffDraft({ ...sample, goal: draft.goal }), draft);
  assert.deepEqual(handoffDraft({ ...sample, done_when: ["Something else"] }).evidence, []);
});

test("no continuation of completed, active or undone work and no truncation of long goals", () => {
  for (const state of ["finished", "working"]) assert.equal(handoffDraft({ ...sample, state }), null);
  assert.equal(handoffDraft({ ...sample, undone: {} }), null);
  const goal = "w".repeat(4000);
  const draft = handoffDraft({ ...sample, state: "stopped", goal, report: null });
  assert.equal(draft.goal, goal);
  assert.equal(draft.fits, false);
  assert.deepEqual(draft.evidence, []);
});

test("only local sources matching a local destination and an explicit project can be chosen", () => {
  const list = [{ id: "to", workspace: "p" }, { id: "from", workspace: "p" }, { id: "else", workspace: "q" }, { id: "mirror", workspace: "p", mirrored_at: 0 }];
  assert.deepEqual(sameProjectChats(list, "to", "p"), list.slice(0, 2));
  for (const id of ["mirror", "unknown", "else"]) assert.deepEqual(sameProjectChats(list, id, "p"), []);
  assert.deepEqual(sameProjectChats(list, "to", null), []);
});
