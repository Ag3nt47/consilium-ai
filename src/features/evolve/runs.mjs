// What the panel says about a run, apart from how it looks.

const STATES = {
  running: { tone: "busy", text: "At work" },
  ready: { tone: "good", text: "Better, waiting for you" },
  no_gain: { tone: "plain", text: "Nothing better found" },
  failed: { tone: "bad", text: "Failed" },
  stopped: { tone: "warn", text: "Stopped" },
  merged: { tone: "good", text: "Merged" },
};
/** A state this window does not know yet is shown by its name, never as a success. */
export const runState = (run) => STATES[run.state] ?? { tone: "plain", text: String(run.state) };

const figure = (value) => value.toLocaleString("en-US", { maximumFractionDigits: Math.abs(value) >= 100 ? 1 : 4 });

export function measured(score, reading) {
  if (!score) return "Not measured";
  const unit = reading === "time" ? " ms" : "";
  return `${figure(score.value)}${unit}${score.spread ? ` (±${figure(score.spread / 2)})` : ""}`;
}

/** "18% better", "4% worse", or how much when the start was zero. */
export function gain(from, to, better) {
  if (from === to) return "the same";
  const good = better === "lower" ? to < from : to > from;
  const how = from === 0 ? figure(Math.abs(to - from)) : `${figure(Math.round((Math.abs(to - from) / Math.abs(from)) * 1000) / 10)}%`;
  return `${how} ${good ? "better" : "worse"}`;
}

/** Which change came from which. The parents of a change always stand before it. */
export function tree({ candidates, best, plan }) {
  const known = new Set(candidates.map((one) => one.number));
  return {
    nodes: candidates.map((one) => ({
      id: String(one.number), label: one.made === "start" ? "Start" : `#${one.number}${one.made === "combined" ? " joined" : ""}`,
      detail: one.score ? measured({ ...one.score, spread: 0 }, plan.reading) : "dropped",
      tone: one.number === best && best !== 0 ? "good" : one.score ? "plain" : "off",
    })),
    edges: candidates.flatMap((one) => one.parents.filter((parent) => known.has(parent)).map((parent) => ({ from: String(parent), to: String(one.number) }))),
  };
}

/** What still has to be filled in, or an empty text. The engine decides again. */
export function planProblem(plan) {
  if (!plan.goal.trim()) return "Say what should get better.";
  if (!plan.files.length) return "Add at least one file that may change.";
  if (plan.files.length > 4) return "At most four files can change in one run.";
  if (!plan.measure.trim()) return "Give the command that measures it.";
  if (/[\r\n]/.test(plan.measure.trim())) return "The measurement has to be one line.";
  return plan.agents.length ? "" : "Choose at least one AI.";
}
