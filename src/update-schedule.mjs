// When the next automatic update check runs. Normally every 30 minutes. While an update is
// expected (main's package.json carries a newer version than the latest release, so a release
// build is in progress), checks run every 5 minutes so the installer is downloaded soon after it
// is published. The expectation ends only when that release appears or main is no longer ahead;
// at worst a stalled release costs about 24 GitHub requests an hour, under the 60 anonymous limit.
export const NORMAL_INTERVAL_MS = 30 * 60 * 1000;
export const EXPECTED_INTERVAL_MS = 5 * 60 * 1000;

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
  return elapsed >= 0 && elapsed < interval ? Math.max(interval - elapsed, 1000) : interval;
}

/** The cache fields for the version now expected (or none). `expectedSince` is dropped so caches
 * written by earlier builds don't carry it forward. */
export function recordExpected(version) {
  return { expected: version || undefined, expectedSince: undefined };
}
