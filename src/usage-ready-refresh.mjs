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
