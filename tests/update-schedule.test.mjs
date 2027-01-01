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

test("rate limits defer expected checks while preserving ordinary scheduling", async () => {
  const { rateLimitUntil, rateLimitRemaining } = await import("../src/update-schedule.mjs");
  const headers = (values) => ({ get: name => values[name] ?? null });
  assert.equal(rateLimitUntil(403, headers({}), now), undefined);
  assert.equal(rateLimitUntil(200, headers({ "Retry-After": "3600" }), now), undefined);
  assert.equal(rateLimitUntil(429, headers({ "Retry-After": "1200" }), now), now + 1_200_000);
  assert.equal(rateLimitUntil(403, headers({ "Retry-After": new Date(now + 600_000).toUTCString() }), now), now + 600_000);
  assert.equal(rateLimitUntil(403, headers({ "X-RateLimit-Remaining": "0", "X-RateLimit-Reset": String(now / 1000 + 3600) }), now), now + 3_600_000);
  assert.equal(rateLimitUntil(429, headers({ "Retry-After": "invalid" }), now), now + EXPECTED_INTERVAL_MS);
  assert.equal(rateLimitUntil(429, headers({ "Retry-After": "1000000000" }), now), now + 86_400_000);
  const cache = { lastCheck: now, expected: "2.0.0", retryNotBefore: now + 1_200_000 };
  assert.equal(rateLimitRemaining(cache, now), 1_200_000);
  assert.equal(nextCheckDelay(cache, now), 1_200_000);
  assert.equal(rateLimitRemaining(cache, now + 1_200_000), 0);
  assert.equal(rateLimitRemaining({ retryNotBefore: "bad" }, now), 0);
});

test("the 24-hour quota limit is anchored to the check, even with corrupt cache data or clock rollback", async () => {
  const { rateLimitRemaining } = await import("../src/update-schedule.mjs");
  const day = 86_400_000;
  const longest = { lastCheck: now, retryNotBefore: now + day };
  assert.equal(rateLimitRemaining(longest, now), day);
  assert.equal(rateLimitRemaining(longest, now + day - 1), 1);
  assert.equal(rateLimitRemaining(longest, now + day), 0);
  for (const cache of [
    { lastCheck: now, retryNotBefore: Number.MAX_SAFE_INTEGER },
    { lastCheck: now, retryNotBefore: now + day + 1 },
    { lastCheck: now + 1, retryNotBefore: now + 60_000 },
    { retryNotBefore: now + 60_000 },
  ]) {
    assert.equal(rateLimitRemaining(cache, now), 0);
    assert.equal(nextCheckDelay(cache, now), NORMAL_INTERVAL_MS);
    assert.equal(rateLimitRemaining(cache, now + 2 * day), 0);
  }
});
