import assert from "node:assert/strict";
import test from "node:test";
import { checkInterval, nextCheckDelay, recordExpected, updateExpected, EXPECTED_INTERVAL_MS, NORMAL_INTERVAL_MS } from "../src/update-schedule.mjs";

const now = 1_800_000_000_000;

test("checks every 30 minutes when no update is expected", () => {
  assert.equal(checkInterval({ lastCheck: now }), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now - 60_000 }, now), NORMAL_INTERVAL_MS - 60_000);
});

test("checks every 5 minutes while a pushed version awaits its release", () => {
  const cache = { lastCheck: now - 60_000, expected: "0.3.68" };
  assert.ok(updateExpected(cache));
  assert.equal(nextCheckDelay(cache, now), EXPECTED_INTERVAL_MS - 60_000);
});

test("an expectation older than four hours still checks every 5 minutes", () => {
  const cache = { lastCheck: now, expected: "0.3.68", expectedSince: now - 5 * 60 * 60 * 1000 };
  assert.equal(checkInterval(cache), EXPECTED_INTERVAL_MS);
});

test("an overdue, missing or future check waits a full interval instead of retrying at once", () => {
  assert.equal(nextCheckDelay({ lastCheck: now - 2 * NORMAL_INTERVAL_MS }, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay(null, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now + 60_000 }, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now - NORMAL_INTERVAL_MS + 10 }, now), 1000);
});

test("the expectation clears when its release appears and drops old start times", () => {
  assert.deepEqual(recordExpected("0.3.68"), { expected: "0.3.68", expectedSince: undefined });
  assert.deepEqual(recordExpected(undefined), { expected: undefined, expectedSince: undefined });
  assert.equal(checkInterval({ lastCheck: now, ...recordExpected(undefined) }), NORMAL_INTERVAL_MS);
});
