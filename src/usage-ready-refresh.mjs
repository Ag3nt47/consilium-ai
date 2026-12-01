/** Keep individual timers below the browser limit and re-check after long sleeps. */
export const MAX_WAIT_MS = 6 * 60 * 60 * 1000;
/** Give the provider time to publish the replenished allowance. */
export const RESET_GRACE_MS = 5_000;

function exhaustedReset(usage) {
  const plan = usage?.overall ?? usage;
  if (!plan || plan.remaining_percent == null || plan.remaining_percent > 0) return null;
  const exhausted = (plan.windows ?? [])
    .filter((window) => window.remaining_percent <= 0)
    .map((window) => window.resets_at)
    .filter((time) => Number.isFinite(time) && time > 0);
  return exhausted.length ? Math.max(...exhausted) : null;
}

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
    const times = [];
    if (Number.isFinite(agent.benched_until) && agent.benched_until > 0) {
      times.push(agent.benched_until);
    }

    const reset = exhaustedReset(agent.usage);
    if (reset !== null) times.push(reset);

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

/** Keep retries per AI and reset. A stale earlier AI must not strand a later reset, and renders
 * must not spend or replenish retry budgets. The refresh callback includes the usage probe. */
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
    for (const entry of due) {
      entry.attempts += 1;
      entry.next = now() + 60_000;
    }
    running = true;
    try {
      await refresh();
    } catch {
      // The regular refresh path reports errors. A transport failure still gets bounded retries.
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
        const reset = exhaustedReset(agent.usage);
        const left = agent.usage?.overall?.remaining_percent ?? agent.usage?.remaining_percent;
        const bench = agent.benched_until ?? 0;
        // Retain elapsed benches through grace and app startup. Only a fresh status snapshot
        // clearing the bench proves it is gone; a rerender is not a recovery signal.
        const at = Math.max(reset ?? (left != null && left <= 0 ? old?.reset ?? 0 : 0),
          Number.isFinite(bench) && bench > 0 ? bench : 0);
        if (!Number.isFinite(at) || at <= 0) continue;
        seen.add(agent.id);
        // Status clears the expired bench before usage arrives. Keep that same reset's budget.
        const expiredBenchCleared = old && old.usageReset === reset && at < old.reset && old.reset <= now();
        if (!old || (old.reset !== at && !expiredBenchCleared)) {
          entries.set(agent.id, { reset: at, usageReset: reset, next: at + RESET_GRACE_MS, attempts: 0 });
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
