import assert from "node:assert/strict";
import { test } from "node:test";
import { checkCleanupReceipt, checkPendingCleanup } from "../scripts/cleanup-trial.mjs";

const request = "[HUMAN_ONLY] Clear up after finished work: fixture";
const card = { conversation: "trial", sender: "consilium", kind: "message", requests: [request], text: "REQUEST: " + request };
const approval = { conversation: "trial", sender: "human", kind: "message", text: "Approved: " + request };
const report = {
  conversation: "trial", sender: "consilium", kind: "system",
  text: "Deleted 2 pieces.\n- late stays: it has changed since you were asked\n- consilium/night-moved stays: it has changed since you were asked",
};
const check = (...events) => checkCleanupReceipt(events, "trial", request);

test("cleanup evidence matches one card, its approval and the native report in order", () => {
  check(card, approval, report);
  assert.throws(() => check(card, report));
  assert.throws(() => check(approval, card, report));
  assert.throws(() => check(card, report, approval));
  assert.throws(() => check(card, approval, approval, report));
  assert.throws(() => check(card, approval, report, report));
});

test("another conversation, card or answer cannot stand in for this approval", () => {
  assert.throws(() => check(card, { ...approval, conversation: "other" }, report));
  assert.throws(() => check({ ...card, requests: [request + " other"] }, approval, report));
  assert.throws(() => check(card, { ...approval, text: "Denied: " + request }, report));
});

test("the report must identify both late changes and the exact deletion count", () => {
  assert.throws(() => check(card, approval, { ...report, text: report.text.replace("late", "spare") }));
  assert.throws(() => check(card, approval, { ...report, text: report.text.replace("2 pieces", "3 pieces") }));
  assert.throws(() => check(card, approval, { ...report, kind: "message" }));
});

test("the driver only receives the matching local, unanswered four-item action", () => {
  const context = { id: "trial", head: "abc", project: "synthetic" };
  const text = request + " (once, ask 0123456789ab)";
  const question = { ...card, requests: [text] };
  const items = [
    { kind: "branch", name: "consilium/night-moved", project: context.project, at: context.head },
    { kind: "branch", name: "consilium/night-merged", project: context.project, at: context.head },
    { kind: "copy", name: "late", project: "", at: context.head },
    { kind: "copy", name: "clean", project: "", at: context.head },
  ];
  const saved = { feature: "stale_files", conversation: "trial", request: text, action: { items } };
  const pending = (history, overrides = {}) => checkPendingCleanup(history, { ...saved, ...overrides }, context);
  assert.equal(pending([question]), text);
  assert.throws(() => pending([question, question]));
  assert.throws(() => pending([question, approval]));
  assert.throws(() => pending([{ ...question, via: "peer" }]));
  assert.throws(() => pending([question], { conversation: "other" }));
  assert.throws(() => pending([question], { request: request + " (once, ask 0123456789ac)" }));
  assert.throws(() => pending([question], { feature: "other" }));
  for (const change of [{ project: "other" }, { at: "moved" }, { name: "personal" }]) {
    assert.throws(() => pending([question], { action: { items: [{ ...items[0], ...change }, ...items.slice(1)] } }));
  }
  assert.throws(() => pending([question], { action: { items: [...items, items[3]] } }));
});
