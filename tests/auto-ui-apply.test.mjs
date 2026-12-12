import assert from "node:assert/strict";
import test from "node:test";
import { IDLE_MS, RESUME_KEY, RESUME_MAX_AGE_MS, readyToApply, saveResume, takeResume } from "../src/auto-ui-apply.mjs";

const base = { enabled: true, staged: true, updating: false, dialogOpen: false, editingOther: false, reading: false, idleMs: IDLE_MS };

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

test("resume point round-trips once", () => {
  const s = memory();
  assert.equal(saveResume(s, { conversation: "c1", draft: "half a thought", version: "0.3.75" }, 1000), true);
  assert.deepEqual(takeResume(s, 2000), { conversation: "c1", draft: "half a thought", version: "0.3.75" });
  assert.equal(takeResume(s, 2000), null, "taken only once");
});

test("stale, future-dated or malformed resume points are dropped", () => {
  const s = memory();
  saveResume(s, { conversation: "c1", draft: "", version: null }, 0);
  assert.equal(takeResume(s, RESUME_MAX_AGE_MS + 1), null);
  saveResume(s, { conversation: "c1", draft: "", version: null }, 5000);
  assert.equal(takeResume(s, 1000), null);
  s.setItem(RESUME_KEY, "{not json");
  assert.equal(takeResume(s), null);
  assert.equal(s.m.has(RESUME_KEY), false);
});

test("storage failures are survivable", () => {
  const broken = { getItem() { throw new Error("x"); }, setItem() { throw new Error("x"); }, removeItem() {} };
  assert.equal(saveResume(broken, { conversation: null, draft: "", version: null }), false);
  assert.equal(takeResume(broken), null);
});
