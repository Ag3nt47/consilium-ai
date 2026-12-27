// What the night shift window says about its jobs (src-tauri/src/night_shift.rs does the work).

/** The person's clock, in minutes ahead of UTC. */
export function clockNow(now = new Date()) {
  return -now.getTimezoneOffset();
}

/** Minutes after midnight as an <input type="time"> writes them, and back. */
export function timeText(minutes) {
  const two = (n) => String(n).padStart(2, "0");
  return `${two(Math.floor(minutes / 60) % 24)}:${two(minutes % 60)}`;
}

export function minutesOf(text) {
  const found = /^(\d{1,2}):(\d{2})$/.exec(text);
  if (!found) return null;
  const [hours, minutes] = [Number(found[1]), Number(found[2])];
  return hours < 24 && minutes < 60 ? hours * 60 + minutes : null;
}

const STATES = {
  waiting: ["Waiting", ""],
  working: ["Working on it", "live"],
  reviewing: ["Another AI is reviewing it", "live"],
  needs_you: ["Needs your answer", "warn"],
  ready: ["Ready to merge", "good"],
  merged: ["Merged", "good"],
  set_aside: ["Set aside", "warn"],
};

export function jobStatus(job) {
  const [text, tone] = STATES[job.state] ?? [job.state, ""];
  if (job.state === "waiting" && job.tries > 0) return { text: "Waiting for a second try", tone };
  if (job.state === "set_aside" && job.files === 0) return { text: "Nothing to change", tone: "" };
  return { text, tone };
}

/** What stands behind a finished job, in one line. */
export function jobProof(job, nameOf) {
  if (!["ready", "merged", "reviewing"].includes(job.state) || !job.files) return "";
  const by = job.who?.length ? ` by ${job.who.map(nameOf).join(" and ")}` : "";
  const parts = [`${job.files} ${job.files === 1 ? "file" : "files"} changed${by}`, `checks: ${job.checks ?? "none"}`];
  if (job.state !== "reviewing") parts.push(job.review ? `reviewed by ${nameOf(job.review.by)}` : "not reviewed by a second AI");
  return parts.join("; ");
}

/** A folder as the person knows it: Windows saves it with a prefix only Windows reads. */
export function folderText(path) {
  return path.replace(/^\\\\\?\\UNC\\/, "\\\\").replace(/^\\\\\?\\/, "");
}

/** Whether there are changes of this job to look at. */
export function hasChanges(job) {
  return Boolean(job.files) && (job.state === "ready" || job.state === "merged" || (job.state === "set_aside" && Boolean(job.copy)));
}

/** What the person can do with a job now. */
export function jobActions(job) {
  if (job.state === "ready") return ["merge", "remove"];
  if (job.state === "set_aside") return ["retry", "remove"];
  return job.state === "working" || job.state === "reviewing" ? [] : ["remove"];
}

/** Said before a job is removed; null when nothing would be lost. */
export function removeQuestion(job) {
  if (job.state === "ready") return "Throw this work away? It is not merged, and this deletes its branch.";
  if (job.copy && job.state !== "merged") return "Remove this job? What was begun in its copy of the project is deleted.";
  return null;
}

/** The line at the top of the window. */
export function shiftText(view) {
  const { shift, settings } = view;
  if (view.running) {
    const { done, set_aside: aside } = shift;
    return view.waiting_for ?? `At work: ${done} done, ${aside} set aside so far.`;
  }
  const next = settings.on ? ` The next one starts at ${timeText(settings.from)}, if Consilium is open and this computer is awake.` : "";
  if (!shift) return settings.on ? next.trim() : "Not set up to start by itself.";
  return `The last one ended: ${shift.done} done, ${shift.set_aside} set aside. ${shift.why ?? ""}${next}`;
}

/** The button beside Mission. Null while there is nothing to tell. */
export function shiftButton(view) {
  if (!view) return null;
  if (view.running) return "Night shift: at work";
  const count = (state) => view.jobs.filter((job) => job.state === state).length;
  if (count("needs_you")) return `Night shift: ${count("needs_you")} for you`;
  return count("ready") ? `Night shift: ${count("ready")} ready` : null;
}

/**
 * Whether the work gets better: jobs that passed at the first try, among the newest ten finished
 * and the ten before. Null until there are enough to compare.
 */
export function progress(jobs) {
  const over = jobs.filter((job) => job.ended && job.files > 0 && ["ready", "merged", "set_aside"].includes(job.state)).sort((a, b) => a.ended - b.ended);
  if (over.length < 6) return null;
  const share = (some) => Math.round((100 * some.filter((job) => job.state !== "set_aside" && job.tries === 0).length) / some.length);
  const newest = over.slice(-10);
  const before = over.slice(-20, -newest.length);
  return { now: share(newest), jobs: newest.length, before: before.length >= 3 ? share(before) : null };
}

/** Said on a finished job that changes the same files as another one. */
export function overlapText({ title, files }) {
  const named = files.slice(0, 3).join(", ");
  const more = files.length > 3 ? ` and ${files.length - 3} more` : "";
  return `Changes the same files as “${title}”: ${named}${more}. Merge one, then run the project's checks before merging the other.`;
}
