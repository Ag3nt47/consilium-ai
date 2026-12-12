import assert from "node:assert/strict";
import test from "node:test";
import { IDLE_MS, RESUME_KEY, RESUME_MAX_AGE_MS, clearResume, mayReload, peekResume, readyToApply, saveResume } from "../src/auto-ui-apply.mjs";

const base = { enabled: true, staged: true, updating: false, dialogOpen: false, editingOther: false, reading: false, attachments: 0, capturing: false, idleMs: IDLE_MS };

function memory() {
  const m = new Map();
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), removeItem: (k) => m.delete(k), m };
}

test("applies only when every safety condition holds", () => {
  assert.equal(readyToApply(base), true);
  assert.equal(readyToApply({ ...base, enabled: false }), false);
  assert.equal(readyToApply({ ...base, staged: false }), false);
  assert.equal(readyToApply({ ...base, updating: true }), false);
  assert.equal(readyToApply({ ...base, dialogOpen: true }), false);
  assert.equal(readyToApply({ ...base, editingOther: true }), false);
  assert.equal(readyToApply({ ...base, reading: true }), false);
  assert.equal(readyToApply({ ...base, idleMs: IDLE_MS - 1 }), false);
});

test("unsent attachments or an active recording block the automatic reload", () => {
  assert.equal(readyToApply({ ...base, attachments: 1 }), false);
  assert.equal(readyToApply({ ...base, capturing: true }), false);
});

test("resume point survives until it is cleared", () => {
  const s = memory();
  assert.equal(saveResume(s, { conversation: "c1", draft: "half a thought", version: "0.3.75" }, 1000), true);
  const point = { conversation: "c1", draft: "half a thought", version: "0.3.75" };
  assert.deepEqual(peekResume(s, 2000), point);
  // A screen that starts and is rolled back before confirming still finds it.
  assert.deepEqual(peekResume(s, 3000), point, "reading doesn't consume it");
  clearResume(s);
  assert.equal(peekResume(s, 3000), null);
});

test("a failed swap clears the saved point", () => {
  const s = memory();
  saveResume(s, { conversation: "c1", draft: "x", version: null }, 1000);
  clearResume(s); // what applyUi does when ui_update_apply rejects
  assert.equal(s.m.has(RESUME_KEY), false);
});

test("stale, future-dated or malformed resume points are ignored", () => {
  const s = memory();
  saveResume(s, { conversation: "c1", draft: "", version: null }, 0);
  assert.equal(peekResume(s, RESUME_MAX_AGE_MS + 1), null);
  saveResume(s, { conversation: "c1", draft: "", version: null }, 5000);
  assert.equal(peekResume(s, 1000), null);
  s.setItem(RESUME_KEY, "{not json");
  assert.equal(peekResume(s), null);
});

test("storage failures are survivable", () => {
  const broken = { getItem() { throw new Error("x"); }, setItem() { throw new Error("x"); }, removeItem() { throw new Error("x"); } };
  assert.equal(saveResume(broken, { conversation: null, draft: "", version: null }), false);
  assert.equal(peekResume(broken), null);
  assert.doesNotThrow(() => clearResume(broken));
});

test("an unsaved draft never reloads automatically, and asks first when manual", () => {
  assert.equal(mayReload({ saved: true, draft: "text", automatic: true }), "yes");
  assert.equal(mayReload({ saved: false, draft: "  ", automatic: true }), "yes");
  assert.equal(mayReload({ saved: false, draft: "text", automatic: true }), "no");
  assert.equal(mayReload({ saved: false, draft: "text", automatic: false }), "ask");
});
