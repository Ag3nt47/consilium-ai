// How a repair is shown: where it stands, and which of the four proofs it has.
const STATES = {
  test: { tone: "busy", text: "Writing a test that fails" },
  fix: { tone: "busy", text: "Repairing" },
  ready: { tone: "good", text: "Ready to look at" },
  merged: { tone: "good", text: "Merged" },
  gave_up: { tone: "warn", text: "Gave up" },
  stopped: { tone: "off", text: "Stopped" },
};
/** A state of a later version is shown as it is, not as something else. */
export const stateOf = (repair) => STATES[repair.state] ?? { tone: "plain", text: String(repair.state) };
export const atWork = (repair) => repair.state === "test" || repair.state === "fix";

/** The runs of the command, and what the last one said. */
export function runs(repair) {
  const all = repair.steps.filter((step) => step.passed !== null && step.passed !== undefined);
  return { count: all.length, failed: all.filter((step) => !step.passed).length, last: all.length ? all[all.length - 1] : null };
}

export function tileState(repairs) {
  if (repairs.some(atWork)) return { kind: "working", text: "Repairing" };
  const ready = repairs.filter((repair) => repair.state === "ready").length;
  return ready ? { kind: "needs", text: `${ready} to look at` } : null;
}
