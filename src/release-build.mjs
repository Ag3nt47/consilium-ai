// Works out whether a Consilium release is being built on GitHub, and roughly how far along it is,
// for the "Building" emblem in the top bar. The inputs are the public Actions API's answers for the
// Release workflow (a list of runs, and one run's jobs); nothing here talks to the network.
//
// GitHub doesn't report a percentage for a running job, so progress is estimated from time: how
// long this run has been going compared with how long recent real release builds took. Finished
// installer jobs are counted exactly, and the figure never claims 100% until the run is over.

/** Used when no recent release build is known: the middle of the 20–45 minute range seen so far. */
export const DEFAULT_BUILD_MS = 30 * 60 * 1000;
/** Shorter successful runs are "already published, nothing to do" runs, not real builds. */
export const MIN_REAL_BUILD_MS = 8 * 60 * 1000;
/** The highest figure shown while installers are still building. */
export const BUILDING_CAP = 95;
/** Shown once every installer is built and only the publish step is left. */
export const PUBLISHING_PERCENT = 98;

const ms = (iso) => {
  const t = Date.parse(iso || "");
  return Number.isFinite(t) ? t : null;
};

/** A run counts only when it can publish an update: started by CI passing on main or by a version
 * tag. Manual runs default to drafts, which never reach anyone's update button. */
function publishing(run) {
  return run && (run.event === "workflow_run" || run.event === "push");
}

/** The release run being built right now, or null. */
export function activeReleaseRun(runs) {
  if (!Array.isArray(runs)) return null;
  return runs.find((run) => publishing(run) && (run.status === "in_progress" || run.status === "queued")) || null;
}

/** The typical length of a real release build: the median of recent successful ones. */
export function typicalBuildMs(runs) {
  if (!Array.isArray(runs)) return DEFAULT_BUILD_MS;
  const lengths = runs
    .filter((run) => publishing(run) && run.status === "completed" && run.conclusion === "success")
    .map((run) => {
      const start = ms(run.run_started_at), end = ms(run.updated_at);
      return start !== null && end !== null ? end - start : 0;
    })
    .filter((length) => length >= MIN_REAL_BUILD_MS)
    .slice(0, 7)
    .sort((a, b) => a - b);
  if (!lengths.length) return DEFAULT_BUILD_MS;
  const mid = lengths.length >> 1;
  return lengths.length % 2 ? lengths[mid] : Math.round((lengths[mid - 1] + lengths[mid]) / 2);
}

/** Installer jobs ("build (…)") in a run, and how many have finished successfully. Null until the
 * prepare job has decided there is something to build. Skipped builds mean nothing will publish. */
export function installerJobs(jobs) {
  if (!Array.isArray(jobs)) return null;
  const builds = jobs.filter((job) => typeof job?.name === "string" && /^build\b/i.test(job.name));
  if (!builds.length || builds.every((job) => job.conclusion === "skipped")) return null;
  const done = builds.filter((job) => job.status === "completed" && job.conclusion === "success").length;
  const failed = builds.some((job) => job.status === "completed" && job.conclusion && job.conclusion !== "success" && job.conclusion !== "skipped");
  return { total: builds.length, done, failed };
}

/**
 * What the emblem shows for an active run: { percent, stage, label }, or null when it shouldn't show
 * (the run isn't building installers, or one of them failed).
 */
export function buildProgress(run, jobs, typicalMs = DEFAULT_BUILD_MS, now = Date.now()) {
  if (!run) return null;
  const installers = installerJobs(jobs);
  if (jobs && !installers) {
    // Prepare has finished and decided there is nothing to build: this run publishes nothing.
    const prepare = jobs.find((job) => job?.name === "prepare");
    if (prepare?.status === "completed") return null;
  }
  if (installers?.failed) return null;
  const start = ms(run.run_started_at) ?? ms(run.created_at) ?? now;
  const elapsed = Math.max(0, now - start);
  let percent = Math.floor((elapsed / Math.max(typicalMs, 60_000)) * 100);
  let stage = "building";
  if (installers && installers.done === installers.total) {
    percent = PUBLISHING_PERCENT;
    stage = "publishing";
  } else {
    // Each finished installer is at least its share of the work.
    if (installers) percent = Math.max(percent, Math.floor((installers.done / installers.total) * 90));
    percent = Math.min(BUILDING_CAP, Math.max(1, percent));
  }
  const remainingMin = Math.max(1, Math.round((typicalMs - elapsed) / 60_000));
  const parts = [stage === "publishing" ? "Publishing the release" : "Building installers"];
  if (installers) parts.push(`${installers.done} of ${installers.total} installers built`);
  if (stage === "building") parts.push(elapsed < typicalMs ? `about ${remainingMin} min left` : "taking longer than usual");
  return { percent, stage, label: parts.join(" · ") };
}
