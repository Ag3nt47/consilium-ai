import assert from "node:assert/strict";
import test from "node:test";
import { checkInterval, nextCheckDelay, recordExpected, updateExpected, EXPECTED_INTERVAL_MS, EXPECTED_WINDOW_MS, NORMAL_INTERVAL_MS } from "../src/update-schedule.mjs";

const now = 10 * EXPECTED_WINDOW_MS;

test("checks every 30 minutes when no update is expected", () => {
  assert.equal(checkInterval({ lastCheck: now }, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now - 60_000 }, now), NORMAL_INTERVAL_MS - 60_000);
});

test("checks every 5 minutes while a pushed version awaits its release", () => {
  const cache = { lastCheck: now - 60_000, expected: "0.3.68", expectedSince: now - 60_000 };
  assert.ok(updateExpected(cache, now));
  assert.equal(nextCheckDelay(cache, now), EXPECTED_INTERVAL_MS - 60_000);
});

test("fast checks stop once the expected window has passed", () => {
  const cache = { lastCheck: now, expected: "0.3.68", expectedSince: now - EXPECTED_WINDOW_MS };
  assert.equal(checkInterval(cache, now), NORMAL_INTERVAL_MS);
});

test("an overdue, missing or future check waits a full interval instead of retrying at once", () => {
  assert.equal(nextCheckDelay({ lastCheck: now - 2 * NORMAL_INTERVAL_MS }, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay(null, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now + 60_000 }, now), NORMAL_INTERVAL_MS);
  assert.equal(nextCheckDelay({ lastCheck: now - NORMAL_INTERVAL_MS + 10 }, now), 1000);
});

test("the expected window keeps its start for the same version and resets for a new one", () => {
  const first = recordExpected({}, "0.3.68", now);
  assert.deepEqual(first, { expected: "0.3.68", expectedSince: now });
  assert.equal(recordExpected(first, "0.3.68", now + 1000).expectedSince, now);
  assert.equal(recordExpected(first, "0.3.69", now + 1000).expectedSince, now + 1000);
  assert.deepEqual(recordExpected(first, undefined, now), { expected: undefined, expectedSince: undefined });
});
