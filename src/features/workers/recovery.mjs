/** The engine resumes the first step with no saved result, even if that step already got a
 * BLOCKED reply. A paused worker with a live heartbeat is still finishing its previous attempt. */
export function workerCheckpoint(job) {
  if (!job || (job.status !== "paused" && job.status !== "needs_you")) return null;
  const index = job.steps.findIndex((step) => step.result === null);
  const step = job.steps[index];
  const last = step?.tries[step.tries.length - 1];
  return {
    settling: job.beat_at !== null,
    number: step ? index + 1 : null,
    counted: step?.counted ?? 0,
    mayHaveEdits: job.access === "edit" && Boolean(last),
  };
}

/** A fresh view can be a different object for the same question. Compare the work and the
 * attempt, never just the job ID. Avoid copying task text into diagnostics or browser storage. */
export function sameCheckpoint(before, after) {
  const prior = workerCheckpoint(before), current = workerCheckpoint(after);
  if (!prior || !current || prior.settling || current.settling || prior.number !== current.number) return false;
  if (["id", "checkpoint", "created_at", "since", "conversation", "agent", "folder", "access", "status", "note"]
    .some((field) => before[field] !== after[field])) return false;
  if (before.steps.length !== after.steps.length || prior.counted !== current.counted) return false;
  if (prior.number === null) return true;
  const old = before.steps[prior.number - 1], next = after.steps[prior.number - 1];
  const last = old.tries.length - 1;
  return old.text === next.text && old.tries.length === next.tries.length &&
    old.tries[last]?.at === next.tries[last]?.at && old.tries[last]?.end === next.tries[last]?.end;
}

/** null means the first roster has not loaded yet. Preserve even the initial default by ID.
 * Once a choice is unavailable, "" keeps the draft unassigned until the person chooses. */
export function workerSelection(workers, chosen) {
  if (!workers) return { worker: undefined, selected: chosen };
  const worker = workers.find((one) => one.may_read && (chosen === null || one.id === chosen));
  return { worker, selected: worker?.id ?? "" };
}
