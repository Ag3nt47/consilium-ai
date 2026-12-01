/**
 * Earliest time any exhausted AI can be tried again.
 *
 * A bench time is authoritative when present. Usage-only snapshots can briefly arrive before the
 * next agent-status snapshot, so include the plan's exhausted windows as well. An individual AI is
 * not ready until all of its exhausted plan windows reset; across AIs, refresh for the first one.
 */
export function nextAgentReadyAt(agents) {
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
    if (earliest === null || ready < earliest) earliest = ready;
  }
  return earliest;
}

/** Wait just beyond the reset boundary; elapsed resets refresh promptly after launch or wake. */
export function agentReadyRefreshDelay(readyAt, now = Date.now()) {
  return readyAt === null ? null : Math.max(0, readyAt - now) + 500;
}
