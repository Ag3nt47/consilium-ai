/** The middle value of a list of numbers, or null for an empty one. */
export function median(values) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b), half = sorted.length >> 1;
  return sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2;
}

/** How long steps that gave a result took, for each AI, started cold and started warm. */
export function latencies(jobs) {
  const rows = new Map();
  for (const job of jobs) {
    for (const step of job.steps) {
      // A BLOCKED reply also ends in "done". Only the final try that actually
      // saved a result measures a completed step.
      const one = step.tries[step.tries.length - 1];
      if (step.result == null || one?.end !== "done" || one.took_ms === null) continue;
      const row = rows.get(job.agent) ?? { agent: job.agent, cold: [], warm: [], coldFirst: [], warmFirst: [] };
      rows.set(job.agent, row);
      row[one.warm ? "warm" : "cold"].push(one.took_ms);
      if (one.first_ms !== null) row[one.warm ? "warmFirst" : "coldFirst"].push(one.first_ms);
    }
  }
  return [...rows.values()].map(({ agent, cold, warm, coldFirst, warmFirst }) => ({
    agent, cold: cold.length, warm: warm.length, coldFirst: median(coldFirst), warmFirst: median(warmFirst), coldTook: median(cold), warmTook: median(warm),
  }));
}
