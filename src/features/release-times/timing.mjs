// The arithmetic behind release and update times. The app's panel and scripts/release-timing.mjs
// share it, so both say the same.

const at = (text) => { const time = Date.parse(text ?? ""); return Number.isNaN(time) ? null : time; };
/** Seconds from one time to the next, or null when one is missing or they are the wrong way round. */
export const between = (from, to) => (from === null || to === null || to < from ? null : Math.round((to - from) / 1000));
export const middle = (values) => { const known = values.filter((value) => value !== null).sort((a, b) => a - b); return known.length ? known[Math.floor(known.length / 2)] : null; };

export function duration(seconds) {
  if (seconds === null || seconds === undefined) return "Not known";
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

const platform = (job) => (/mac/i.test(job.name) ? "macOS" : /windows/i.test(job.name) ? "Windows" : /ubuntu|linux/i.test(job.name) ? "Linux" : null);
/** The save at the end of rust-cache is skipped when the stored build was exactly the right one. */
const SAVED = 20;

function buildJob(job) {
  const steps = (job.steps ?? []).map((step) => ({ name: step.name, took: between(at(step.began), at(step.ended)) }));
  // A step that was passed over is listed with no time at all, so the longest of the matching ones counts.
  const took = (pattern) => steps.filter((step) => pattern.test(step.name) && step.took !== null).reduce((most, step) => Math.max(most ?? 0, step.took), null);
  const save = took(/^Post Run Swatinem\/rust-cache/i), began = at(job.began), asked = at(job.asked);
  return {
    platform: platform(job), runner: job.runner, ended: at(job.ended),
    // A job carried over from an earlier attempt began before it was asked for: its wait is not known.
    queue: between(asked, began), took: between(began, at(job.ended)),
    bundle: took(/tauri-action|Build preview bundles/i), cacheLoad: took(/^Run Swatinem\/rust-cache/i), cacheSave: save,
    cache: save === null ? "unknown" : save < SAVED ? "reused" : "rebuilt",
    packages: took(/Linux system libraries/i),
  };
}

// The Apple check is inside the build. Intel runs after all three builds, so
// counting that job as a fourth build would distort both platform and cache data.
function installerChecks(jobs, ready) {
  const mac = jobs.find((job) => /^build/.test(job.name) && platform(job) === "macOS");
  const intel = jobs.find((job) => job.name === "verify-intel");
  const stepTime = (job, target) => {
    const step = job?.steps?.find((one) => one.name === `Verify universal macOS installer on ${target}`);
    const took = between(at(step?.began), at(step?.ended));
    return took || null; // Zero-length steps can be skipped.
  };
  const appleCheck = stepTime(mac, "Apple silicon");
  if (!intel && appleCheck === null) return null;
  const began = at(intel?.began), ended = at(intel?.ended);
  const wait = between(ready, began), job = between(began, ended);
  return {
    appleCheck, intelCheck: stepTime(intel, "Intel"), intelWait: wait, intelJob: job,
    afterBuilds: wait !== null && job !== null ? between(ready, ended) : null,
  };
}

/** One release run: where its time went, and what would have been ready without the slowest platform. */
export function releaseRun(run, releases = []) {
  const jobs = (run.jobs ?? []).filter((job) => job.result === "success");
  const prepare = jobs.find((job) => job.name === "prepare"), publish = jobs.find((job) => job.name === "publish");
  const builds = jobs.filter((job) => /^build/.test(job.name)).map(buildJob).filter((job) => job.platform);
  // A preview can share a commit with a subsequent publication.
  const release = publish && run.sha ? releases.find((one) => one.sha === run.sha) : null;
  // A second attempt keeps the jobs that passed, so the time from its beginning says nothing.
  const whole = (run.attempt ?? 1) === 1;
  // Keep individual measurements, but only compare a complete three-platform build.
  const platforms = ["macOS", "Windows", "Linux"];
  const complete = whole && builds.length === platforms.length && platforms.every((name) =>
    builds.some((job) => job.platform === name && job.took !== null));
  const [last, second] = complete ? [...builds].sort((a, b) => b.ended - a.ended) : [];
  const ready = last?.ended ?? null;
  return {
    checks: installerChecks(jobs, ready),
    id: run.id, version: release?.version ?? null, attempt: run.attempt ?? 1, published: at(release?.published) ?? at(publish?.ended),
    // Before the first job: the release before it was still being built.
    waited: whole ? between(at(run.created), at(prepare?.began)) : null, builds,
    build: between(at(prepare?.ended), ready),
    total: whole ? between(at(run.created), at(publish?.ended)) : null,
    slowest: last?.platform ?? null, heldUp: between(second?.ended ?? null, ready),
  };
}

/** For each platform and kind of runner: the middle build time with the build cache reused and without. */
export function byPlatform(runs) {
  const groups = new Map();
  for (const job of runs.flatMap((run) => run.builds)) {
    // The label the job really ran on: the same platform can be built on two kinds of machine.
    const key = `${job.platform} on ${job.runner || "an unnamed runner"}`;
    if (!groups.has(key)) groups.set(key, { key, platform: job.platform, runner: job.runner, jobs: [] });
    groups.get(key).jobs.push(job);
  }
  return [...groups.values()].map(({ jobs, ...group }) => {
    const of = (cache) => jobs.filter((job) => job.cache === cache);
    return {
      ...group, count: jobs.length, queue: middle(jobs.map((job) => job.queue)), took: middle(jobs.map((job) => job.took)), bundle: middle(jobs.map((job) => job.bundle)),
      reused: middle(of("reused").map((job) => job.bundle)), reusedCount: of("reused").length, rebuilt: middle(of("rebuilt").map((job) => job.bundle)), rebuiltCount: of("rebuilt").length,
    };
  }).sort((a, b) => (b.took ?? 0) - (a.took ?? 0));
}

/** What the numbers say, in sentences. Only what was measured, and with how many runs. */
export function findings(runs) {
  const said = [], platforms = byPlatform(runs), held = runs.filter((run) => run.heldUp !== null && run.published !== null);
  if (held.length) {
    const slowest = middle(held.map((run) => run.heldUp)), names = [...new Set(held.map((run) => run.slowest))];
    said.push(`${names.join(" or ")} was built last in ${held.length === 1 ? "the one whole run" : `each of ${held.length} whole runs`}; the other installers stood ready ${duration(slowest)} before it (middle value) and were published with it.`);
  }
  const checked = runs.filter((run) => run.checks?.afterBuilds != null && run.published !== null);
  if (checked.length) {
    const delay = middle(checked.map((run) => run.checks.afterBuilds));
    said.push(`Intel verification finished ${duration(delay)} after the last build, including runner wait (middle value across ${checked.length} published ${checked.length === 1 ? "run" : "runs"}).`);
  }
  const waited = middle(runs.map((run) => run.waited));
  if (waited !== null) said.push(`A release run waited ${duration(waited)} for its first job (middle value). Release runs go one after another, so a version waits for the one before it.`);
  for (const group of platforms) {
    if (group.reused === null || group.rebuilt === null) continue;
    said.push(`${group.key}: ${duration(group.reused)} with the build cache reused (${group.reusedCount}), ${duration(group.rebuilt)} when it had to be rebuilt (${group.rebuiltCount}).`);
  }
  for (const name of new Set(platforms.map((group) => group.platform))) {
    const kinds = platforms.filter((group) => group.platform === name && group.bundle !== null).sort((a, b) => a.bundle - b.bundle);
    if (kinds.length > 1) said.push(`${name} took ${duration(kinds[0].bundle)} on ${kinds[0].runner} (${kinds[0].count}) and ${duration(kinds.at(-1).bundle)} on ${kinds.at(-1).runner} (${kinds.at(-1).count}).`);
  }
  return said;
}

/** One update of this computer, joined with when GitHub published it. */
export function updateRow(update, releases = []) {
  const release = releases.find((one) => one.version === update.version);
  const span = (from, to) => between(from ?? null, to ?? null);
  return {
    version: update.version, from: update.from, os: update.os, failed: update.failed, bytes: update.bytes ?? null, began: update.began ?? null,
    noticed: release ? span(at(release.published), update.began) : null, load: span(update.began, update.loaded), stage: span(update.loaded, update.staged),
    waited: span(update.staged, update.installing), restart: span(update.installing, update.running),
    total: release ? span(at(release.published), update.running) : span(update.began, update.running),
  };
}

/** Native history is appended in start order. A completed transfer may still fail verification. */
export function latestStagedInstaller(updates) {
  const validTime = (value) => Number.isSafeInteger(value) && value >= 0 && Number.isFinite(new Date(value).getTime());
  let latest = null;
  for (const { version, bytes, loaded, staged, failed } of updates) {
    if (failed || !Number.isSafeInteger(bytes) || bytes <= 0 ||
      !validTime(loaded) || !validTime(staged) || staged < loaded) continue;
    if (!latest || loaded >= latest.loaded) latest = { version, bytes, loaded };
  }
  return latest;
}
