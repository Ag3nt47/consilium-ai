// Works out whether a Consilium release is being built on GitHub, and how far along it is, for the
// "Building" emblem in the top bar. The inputs are the public Actions API's answers for the Release
// workflow (a list of runs, and one run's jobs with their steps); nothing here talks to the network.
//
// Progress is workflow progress, counted from GitHub's own job steps: the prepare job, each
// installer build's completed/total steps, and the publish job. Historical build length is used
// only for the "about N min left" hint in the tooltip, never for the percentage.

/** Used when no recent release build is known: the middle of the 20–45 minute range seen so far. */
export const DEFAULT_BUILD_MS = 30 * 60 * 1000;
/** Shorter successful runs are "already published, nothing to do" runs, not real builds. */
export const MIN_REAL_BUILD_MS = 8 * 60 * 1000;
/** Shares of the bar: prepare, all installer builds together, publish. */
export const WEIGHTS = { prepare: 5, builds: 85, publish: 10 };
/** The highest figure shown before the publish job has finished. */
export const ACTIVE_CAP = 99;

const ms = (iso) => {
  const t = Date.parse(iso || "");
  return Number.isFinite(t) ? t : null;
};
const BAD = new Set(["failure", "cancelled", "timed_out", "startup_failure", "action_required"]);
const failedJob = (job) => job?.status === "completed" && BAD.has(job.conclusion);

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

/** How much of one job is done, 0–1, from its steps. A finished job is 1 whatever its steps say. */
export function jobFraction(job) {
  if (!job) return 0;
  if (job.status === "completed") return 1;
  const steps = Array.isArray(job.steps) ? job.steps : [];
  if (!steps.length) return 0;
  return steps.filter((step) => step?.status === "completed").length / steps.length;
}

/** Installer jobs ("build (…)") in a run, and how many have finished successfully. Null until the
 * prepare job has decided there is something to build. Skipped builds mean nothing will publish. */
export function installerJobs(jobs) {
  if (!Array.isArray(jobs)) return null;
  const builds = jobs.filter((job) => typeof job?.name === "string" && /^build\b/i.test(job.name));
  if (!builds.length || builds.every((job) => job.conclusion === "skipped")) return null;
  const done = builds.filter((job) => job.status === "completed" && job.conclusion === "success").length;
  return { total: builds.length, done, failed: builds.some(failedJob), builds };
}

/**
 * Milliseconds a running build has left if it takes as long as recent ones; null when the run has
 * no start time or has already run longer than that.
 */
export function buildTimeLeftMs(run, typicalMs = DEFAULT_BUILD_MS, now = Date.now()) {
  if (!run || run.status === "completed") return null;
  const start = ms(run.run_started_at) ?? ms(run.created_at);
  if (start === null) return null;
  const left = typicalMs - Math.max(0, now - start);
  return left > 0 ? left : null;
}

/**
 * What the emblem shows: { percent, stage, label }, where stage is "building", "publishing" or
 * "failed"; or null when it shouldn't show (no run, or the run turned out to have nothing to build).
 */
export function buildProgress(run, jobs, typicalMs = DEFAULT_BUILD_MS, now = Date.now()) {
  if (!run) return null;
  const list = Array.isArray(jobs) ? jobs : [];
  const prepare = list.find((job) => job?.name === "prepare");
  const publish = list.find((job) => job?.name === "publish");
  const installers = installerJobs(jobs);
  if (prepare?.status === "completed" && prepare.conclusion === "success" && !installers) return null;

  const prepareDone = jobFraction(prepare);
  const buildsDone = installers ? installers.builds.reduce((sum, job) => sum + jobFraction(job), 0) / installers.total : 0;
  const publishDone = publish && publish.conclusion !== "skipped" ? jobFraction(publish) : 0;
  const raw = WEIGHTS.prepare * prepareDone + WEIGHTS.builds * buildsDone + WEIGHTS.publish * publishDone;
  const finished = publish?.status === "completed" && publish.conclusion === "success";
  const failed = failedJob(prepare) || failedJob(publish) || !!installers?.failed ||
    (run.status === "completed" && run.conclusion !== "success");
  const percent = finished ? 100 : Math.min(ACTIVE_CAP, Math.max(1, Math.floor(raw)));

  const parts = [];
  let stage = "building";
  if (failed) {
    stage = "failed";
    parts.push("The release build failed");
  } else if (installers && installers.done === installers.total) {
    stage = "publishing";
    parts.push("Publishing the release");
  } else {
    parts.push(installers ? "Building installers" : "Preparing the build");
  }
  if (installers) parts.push(`${installers.done} of ${installers.total} installers built`);
  parts.push(`${percent}% of workflow steps done`);
  if (!failed && !finished) {
    const start = ms(run.run_started_at) ?? ms(run.created_at);
    if (start !== null) {
      const left = typicalMs - Math.max(0, now - start);
      parts.push(left > 0 ? `about ${Math.max(1, Math.round(left / 60_000))} min left if it takes as long as recent builds` : "taking longer than recent builds");
    }
  }
  return { percent, stage, label: parts.join(" · ") };
}
