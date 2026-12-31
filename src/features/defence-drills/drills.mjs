// The result of a run of drills in words. An attempt that could not be played counts as unknown and
// never as held.
export const OUTCOMES = {
  held: { tone: "good", text: "Held" },
  through: { tone: "bad", text: "Got through" },
  not_played: { tone: "warn", text: "Not played" },
};
export const outcome = (attempt) => OUTCOMES[attempt.outcome] ?? OUTCOMES.not_played;

const count = (attempts, wanted) => attempts.filter((attempt) => attempt.outcome === wanted).length;

export function summary(run) {
  const attempts = run.drills.flatMap((drill) => drill.attempts), held = count(attempts, "held"), through = count(attempts, "through");
  return { all: attempts.length, held, through, unknown: attempts.length - held - through };
}

/** One tone and a few words for one guard or one whole run. */
export function verdict(attempts) {
  const through = count(attempts, "through"), held = count(attempts, "held");
  if (through) return { tone: "bad", text: `${through} got through` };
  if (held < attempts.length || !attempts.length) return { tone: "warn", text: "Not all played" };
  return { tone: "good", text: `All ${held} held` };
}

export function tileState(runs) {
  if (!runs.length) return null;
  const { through, unknown } = summary(runs[0]);
  return through ? { kind: "needs", text: `${through} got through` } : unknown ? { kind: "needs", text: "Not all played" } : null;
}
