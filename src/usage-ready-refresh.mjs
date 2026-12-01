/** Keep individual timers below the browser limit and re-check after long sleeps. */
export const MAX_WAIT_MS = 6 * 60 * 60 * 1000;
/** Give the provider time to publish the replenished allowance. */
export const RESET_GRACE_MS = 5_000;

/**
 * Earliest time any exhausted AI can be tried again.
 *
 * A bench time is authoritative when present. Usage-only snapshots can briefly arrive before the
 * next agent-status snapshot, so include the plan's exhausted windows as well. An individual AI is
 * not ready until all of its exhausted plan windows reset; across AIs, refresh for the first one.
 * Pass `after` to consider only AIs that become ready later than that time.
 */
export function nextAgentReadyAt(agents, after = -Infinity) {
  let earliest = null;
  for (const agent of agents) {
    if (agent.member === false) continue;
    const times = [];
    if (Number.isFinite(agent.benched_until) && agent.benched_until > 0) {
      times.push(agent.benched_until);
    }

    const usage = agent.usage;
    const plan = usage?.overall ?? usage;
    if (plan && plan.remaining_percent <= 0) {
      const exhausted = (plan.windows ?? [])
        .filter((window) => window.remaining_percent <= 0)
        .map((window) => window.resets_at)
        .filter((time) => Number.isFinite(time) && time > 0);
      if (exhausted.length) times.push(Math.max(...exhausted));
    }

    if (!times.length) continue;
    const ready = Math.max(...times);
    // `after` skips AIs whose reset has already passed, so one AI that stays out after its retries
    // cannot hide a later reset belonging to another AI.
    if (ready <= after) continue;
    if (earliest === null || ready < earliest) earliest = ready;
  }
  return earliest;
}

/** Wait just beyond the reset boundary, with bounded waits for long resets and sleep recovery. */
export function agentReadyRefreshDelay(readyAt, now = Date.now()) {
  return readyAt === null
    ? null
    : Math.min(MAX_WAIT_MS, Math.max(0, readyAt - now) + RESET_GRACE_MS);
}

/** Return the reset that makes a zero-percent usage snapshot eligible to recover. */
function exhaustedReset(usage) {
  if (!usage) return null;
  const plan = usage.overall ?? usage;
  if (plan.remaining_percent == null || plan.remaining_percent > 0) return null;
  const windows = plan.windows ?? [];
  const exhausted = windows.filter((window) => (window.remaining_percent ?? 0) <= 0);
  const relevant = exhausted.length ? exhausted : windows;
  const resets = relevant
    .map((window) => window.resets_at ?? 0)
    .filter((time) => Number.isFinite(time) && time > 0);
  return resets.length ? Math.max(...resets) : null;
}

/**
 * Refresh due cards even if a request fails or another AI resets later.
 *
 * Retry state belongs to one council member and one reset time. It is consumed only when a timed
 * probe starts, so intermediate status/usage renders cannot replenish or spend another AI's budget.
 */
export function createAgentReadyScheduler(refresh, {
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
    const pending = [...entries.values()].filter((entry) => entry.attempts < 6);
    if (!pending.length) return;
    const at = Math.min(...pending.map((entry) => entry.next));
    timer = setTimer(tick, Math.min(MAX_WAIT_MS, Math.max(0, at - now())));
  }

  async function tick() {
    timer = null;
    if (stopped) return;
    const due = [...entries.values()]
      .filter((entry) => entry.attempts < 6 && entry.next <= now());
    if (!due.length) {
      plan();
      return;
    }
    for (const entry of due) {
      entry.attempts += 1;
      entry.next = now() + 60_000;
    }
    running = true;
    try {
      await refresh();
    } catch {
      // The normal refresh path reports errors. A transport failure still gets bounded retries.
    } finally {
      running = false;
      plan();
    }
  }

  return {
    update(agents) {
      if (stopped) return;
      const seen = new Set();
      for (const agent of agents ?? []) {
        if (!agent.id || agent.member === false) continue;
        const old = entries.get(agent.id);
        const usageReset = exhaustedReset(agent.usage);
        const remaining = agent.usage?.overall?.remaining_percent
          ?? agent.usage?.remaining_percent;
        const bench = agent.benched_until ?? 0;
        // Keep a passed reset while usage still reads zero. Dropping it here loses its retries.
        const reset = Math.max(
          usageReset ?? (remaining != null && remaining <= 0 ? old?.reset ?? 0 : 0),
          Number.isFinite(bench) && bench > 0 ? bench : 0,
        );
        if (!Number.isFinite(reset) || reset <= 0) continue;
        seen.add(agent.id);
        // Status can clear an expired bench before the slower usage probe completes. That is the
        // same reset attempt, not a new earlier reset with a replenished budget.
        const expiredBenchCleared = old
          && old.usageReset === usageReset
          && reset < old.reset
          && old.reset <= now();
        if (!old || (old.reset !== reset && !expiredBenchCleared)) {
          entries.set(agent.id, {
            reset,
            usageReset,
            next: reset + RESET_GRACE_MS,
            attempts: 0,
          });
        }
      }
      for (const id of entries.keys()) {
        if (!seen.has(id)) entries.delete(id);
      }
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
