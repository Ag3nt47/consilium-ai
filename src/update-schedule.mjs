// When the next automatic update check runs. Normally every 30 minutes. While an update is
// expected (main's package.json carries a newer version than the latest release, so a release
// build is in progress), checks run every 5 minutes so the installer is downloaded soon after it
// is published. The expectation ends only when that release appears or main is no longer ahead;
// at worst a stalled release costs about 24 GitHub requests an hour, under the 60 anonymous limit.
export const NORMAL_INTERVAL_MS = 30 * 60 * 1000;
export const EXPECTED_INTERVAL_MS = 5 * 60 * 1000;
const MAX_BACKOFF_MS = 24 * 60 * 60 * 1000;

/** GitHub's rate limit response may include seconds or an HTTP date, and the
 * primary quota reset is expressed as epoch seconds. Do not mistake a normal
 * permission error for a rate limit. Unknown/invalid hints get a bounded delay. */
export function rateLimitUntil(status, headers, now = Date.now()) {
  const retry = headers.get("Retry-After");
  const exhausted = headers.get("X-RateLimit-Remaining") === "0";
  if (status !== 429 && (status !== 403 || (!retry && !exhausted))) return undefined;
  const reset = headers.get("X-RateLimit-Reset");
  const retryTime = typeof retry === "string" && /^[0-9]+$/.test(retry)
    ? now + Number(retry) * 1000 : Date.parse(retry ?? "");
  const resetTime = exhausted && typeof reset === "string" && /^[0-9]+$/.test(reset)
    ? Number(reset) * 1000 : NaN;
  const hints = [retryTime, resetTime].filter(time => Number.isFinite(time) && time > now);
  const delay = hints.length ? Math.max(1000, Math.min(MAX_BACKOFF_MS, Math.max(...hints) - now)) : EXPECTED_INTERVAL_MS;
  return now + delay;
}

export function rateLimitRemaining(cache, now = Date.now()) {
  const until = cache?.retryNotBefore;
  const checked = cache?.lastCheck;
  // Bound the original interval. Capping each new wait separately would let a
  // corrupt deadline defer all checks for another day, every day.
  if (!Number.isSafeInteger(checked) || checked < 0 || checked > now ||
      !Number.isSafeInteger(until) || until - checked > MAX_BACKOFF_MS) return 0;
  return Math.max(0, until - now);
}

/** True while a pushed version is waiting for its release. */
export function updateExpected(cache) {
  return typeof cache?.expected === "string" && cache.expected.length > 0;
}

/** How long a successful check stays fresh. */
export function checkInterval(cache) {
  return updateExpected(cache) ? EXPECTED_INTERVAL_MS : NORMAL_INTERVAL_MS;
}

/** Milliseconds until the next scheduled check (at least one second). A check that is overdue
 * (the last one failed and wrote nothing) or a clock that moved backwards waits a full interval. */
export function nextCheckDelay(cache, now = Date.now()) {
  const interval = checkInterval(cache);
  const elapsed = now - (cache?.lastCheck || 0);
  const scheduled = elapsed >= 0 && elapsed < interval ? Math.max(interval - elapsed, 1000) : interval;
  return Math.max(scheduled, rateLimitRemaining(cache, now));
}

/** The cache fields for the version now expected (or none). `expectedSince` is dropped so caches
 * written by earlier builds don't carry it forward. */
export function recordExpected(version) {
  return { expected: version || undefined, expectedSince: undefined };
}
