import test from "node:test";
import assert from "node:assert/strict";
import { nextComeback, comebackDelay, GRACE_MS, MAX_WAIT_MS } from "../src/usage-comeback.mjs";

const now = 1_000_000;

test("nobody waiting means no timer", () => {
  assert.equal(comebackDelay([{ usage: { remaining_percent: 40, windows: [] } }], now), null);
  assert.equal(comebackDelay([{ benched_until: now - 1 }], now), null);
});

test("benched AI comes back at its bench time plus grace", () => {
  assert.equal(comebackDelay([{ benched_until: now + 60_000 }], now), 60_000 + GRACE_MS);
});

test("0% overall usage waits for the latest exhausted window", () => {
  const usage = {
    remaining_percent: 0,
    windows: [],
    overall: { label: "x", shared: false, remaining_percent: 0, windows: [
      { label: "5h", remaining_percent: 0, resets_at: now + 10_000 },
      { label: "week", remaining_percent: 0, resets_at: now + 20_000 },
      { label: "other", remaining_percent: 50, resets_at: now + 5_000 },
    ] },
  };
  assert.equal(nextComeback([{ usage }], now), now + 20_000);
});

test("bench and usage both must pass; earliest AI wins", () => {
  const usage = { remaining_percent: 0, windows: [{ label: "5h", remaining_percent: 0, resets_at: now + 30_000 }] };
  assert.equal(nextComeback([{ benched_until: now + 10_000, usage }, { benched_until: now + 50_000 }], now), now + 30_000);
});

test("model at 0% with plan room is not waited on", () => {
  const usage = { remaining_percent: 0, windows: [{ label: "m", remaining_percent: 0, resets_at: now + 1 }],
    overall: { label: "x", shared: false, remaining_percent: 30, windows: [] } };
  assert.equal(nextComeback([{ usage }], now), null);
});

test("long waits are capped", () => {
  assert.equal(comebackDelay([{ benched_until: now + 95 * 3600_000 }], now), MAX_WAIT_MS);
});
