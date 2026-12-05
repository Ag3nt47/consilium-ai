// When the next automatic update check runs. Normally every 30 minutes. While an update is
// expected (main's package.json carries a newer version than the latest release, so a release
// build is in progress), checks run every 5 minutes so the installer is downloaded soon after it
// is published. Fast checks stop after EXPECTED_WINDOW_MS so a stalled release can't keep them up.
export const NORMAL_INTERVAL_MS = 30 * 60 * 1000;
export const EXPECTED_INTERVAL_MS = 5 * 60 * 1000;
export const EXPECTED_WINDOW_MS = 4 * 60 * 60 * 1000;

/** True while an expected version recorded at `expectedSince` still warrants fast checks. */
export function updateExpected(cache, now = Date.now()) {
  return !!cache?.expected && typeof cache.expectedSince === "number" &&
    now - cache.expectedSince >= 0 && now - cache.expectedSince < EXPECTED_WINDOW_MS;
}

/** How long a successful check stays fresh. */
export function checkInterval(cache, now = Date.now()) {
  return updateExpected(cache, now) ? EXPECTED_INTERVAL_MS : NORMAL_INTERVAL_MS;
}

/** Milliseconds until the next scheduled check (at least one second). A check that is overdue
 * (the last one failed and wrote nothing) or a clock that moved backwards waits a full interval. */
export function nextCheckDelay(cache, now = Date.now()) {
  const interval = checkInterval(cache, now);
  const elapsed = now - (cache?.lastCheck || 0);
  return elapsed >= 0 && elapsed < interval ? Math.max(interval - elapsed, 1000) : interval;
}

/** Keeps the original start of an expected version so the fast-check window doesn't restart. */
export function recordExpected(cache, version, now = Date.now()) {
  if (!version) return { expected: undefined, expectedSince: undefined };
  if (cache?.expected === version && typeof cache.expectedSince === "number") {
    return { expected: version, expectedSince: cache.expectedSince };
  }
  return { expected: version, expectedSince: now };
}
