// When an AI that ran out of usage is due back, so its council box can be refreshed then (#comeback).

/** Longest single wait; setTimeout overflows past ~24.8 days, and a long sleep can drift. */
export const MAX_WAIT_MS = 6 * 60 * 60 * 1000;
/** Grace after the reset so the provider has applied it before we ask again. */
export const GRACE_MS = 5000;

function exhaustedReset(usage) {
  if (!usage) return null;
  const meter = usage.overall ?? null;
  const percent = meter ? meter.remaining_percent : usage.remaining_percent;
  if (percent == null || percent > 0) return null;
  const windows = (meter ? meter.windows : usage.windows) ?? [];
  const zero = windows.filter((w) => (w.remaining_percent ?? 0) <= 0);
  const pool = zero.length ? zero : windows;
  const ahead = pool.map((w) => w.resets_at ?? 0).filter((t) => Number.isFinite(t) && t > 0);
  // Out of usage ends when the last exhausted window resets.
  return ahead.length ? Math.max(...ahead) : null;
}

/** The earliest future time (ms) any AI is due back, from Consilium's bench or its 0% usage. */
export function nextComeback(agents, now = Date.now()) {
  let soonest = null;
  for (const a of agents ?? []) {
    const times = [];
    if (a.benched_until && a.benched_until > now) times.push(a.benched_until);
    const r = exhaustedReset(a.usage);
    if (r && r > now) times.push(r);
    if (!times.length) continue;
    // Both must have passed for the AI to really be back.
    const back = Math.max(...times);
    if (soonest == null || back < soonest) soonest = back;
  }
  return soonest;
}

/** How long to wait before refreshing, or null when nobody is waiting on a reset. */
export function comebackDelay(agents, now = Date.now()) {
  const at = nextComeback(agents, now);
  if (at == null) return null;
  return Math.min(MAX_WAIT_MS, Math.max(0, at - now) + GRACE_MS);
}

/** Refresh due cards even if a status request fails or another AI resets much later. Retry state
 * belongs to the AI and reset time, and is consumed only when a timed probe actually starts. */
export function createComebackScheduler(refresh, {
  now = Date.now,
  setTimer = (fn, delay) => globalThis.setTimeout(fn, delay),
  clearTimer = (timer) => globalThis.clearTimeout(timer),
} = {}) {
  const entries = new Map();
  let timer = null;
  let stopped = false;
  let running = false;

  function plan() {
    if (timer != null) clearTimer(timer);
    timer = null;
    if (stopped || running) return;
    const pending = [...entries.values()].filter((e) => e.attempts < 6);
    if (!pending.length) return;
    const at = Math.min(...pending.map((e) => e.next));
    timer = setTimer(tick, Math.min(MAX_WAIT_MS, Math.max(0, at - now())));
  }

  async function tick() {
    timer = null;
    if (stopped) return;
    const due = [...entries.values()].filter((e) => e.attempts < 6 && e.next <= now());
    if (!due.length) { plan(); return; }
    for (const e of due) {
      e.attempts += 1;
      e.next = now() + 60_000;
    }
    running = true;
    try {
      await refresh();
    } catch {
      // The normal refresh path owns error reporting; a transport failure still gets retries.
    } finally {
      running = false;
      plan();
    }
  }

  return {
    update(agents) {
      if (stopped) return;
      const seen = new Set();
      for (const a of agents ?? []) {
        if (!a.id || a.member === false) continue;
        const old = entries.get(a.id);
        const reset = exhaustedReset(a.usage);
        const left = a.usage?.overall?.remaining_percent ?? a.usage?.remaining_percent;
        const bench = a.benched_until ?? 0;
        // Keep the passed reset while usage still reads zero. Dropping it here loses retries.
        const at = Math.max(reset ?? (left != null && left <= 0 ? old?.reset ?? 0 : 0), bench > now() ? bench : 0);
        if (!Number.isFinite(at) || at <= 0) continue;
        seen.add(a.id);
        // Status clears the expired bench before usage finishes refreshing. That is still the
        // same reset attempt, not a new (earlier) reset with a fresh budget and immediate probe.
        const expiredBenchCleared = old && old.usageReset === reset && at < old.reset && old.reset <= now();
        if (!old || (old.reset !== at && !expiredBenchCleared)) {
          entries.set(a.id, { reset: at, usageReset: reset, next: at + GRACE_MS, attempts: 0 });
        }
      }
      for (const id of entries.keys()) if (!seen.has(id)) entries.delete(id);
      plan();
    },
    stop() {
      stopped = true;
      if (timer != null) clearTimer(timer);
      timer = null;
      entries.clear();
    },
  };
}
