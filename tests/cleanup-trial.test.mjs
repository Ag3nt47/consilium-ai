import assert from "node:assert/strict";
import { test } from "node:test";
import { checkCleanupReceipt } from "../scripts/cleanup-trial.mjs";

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
