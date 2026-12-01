// When an AI that ran out of usage is due back, so its council box can be refreshed then (#comeback).

/** Longest single wait; setTimeout overflows past ~24.8 days, and a long sleep can drift. */
export const MAX_WAIT_MS = 6 * 60 * 60 * 1000;
/** Grace after the reset so the provider has applied it before we ask again. */
export const GRACE_MS = 5000;

function exhaustedReset(usage, now) {
  if (!usage) return null;
  const meter = usage.overall ?? null;
  const percent = meter ? meter.remaining_percent : usage.remaining_percent;
  if (percent == null || percent > 0) return null;
  const windows = (meter ? meter.windows : usage.windows) ?? [];
  const zero = windows.filter((w) => (w.remaining_percent ?? 0) <= 0);
  const pool = zero.length ? zero : windows;
  const ahead = pool.map((w) => w.resets_at ?? 0).filter((t) => t > now);
  // Out of usage ends when the last exhausted window resets.
  return ahead.length ? Math.max(...ahead) : null;
}

/** The earliest future time (ms) any AI is due back, from Consilium's bench or its 0% usage. */
export function nextComeback(agents, now = Date.now()) {
  let soonest = null;
  for (const a of agents ?? []) {
    const times = [];
    if (a.benched_until && a.benched_until > now) times.push(a.benched_until);
    const r = exhaustedReset(a.usage, now);
    if (r) times.push(r);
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
