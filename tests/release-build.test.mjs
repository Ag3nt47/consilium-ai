import test from "node:test";
import assert from "node:assert/strict";
import { activeReleaseRun, buildProgress, typicalBuildMs, installerJobs, jobFraction, DEFAULT_BUILD_MS, ACTIVE_CAP } from "../src/release-build.mjs";

const MIN = 60_000;
const at = (m) => new Date(Date.UTC(2026, 11, 12, 19, 0) + m * MIN).toISOString();
const run = (over) => ({ id: 1, event: "workflow_run", status: "completed", conclusion: "success", run_started_at: at(0), updated_at: at(30), ...over });
const steps = (done, total) => Array.from({ length: total }, (_, i) => ({ status: i < done ? "completed" : "queued" }));
const job = (name, status = "in_progress", conclusion = null, s = []) => ({ name, status, conclusion, steps: s });
const ok = (name) => job(name, "completed", "success", steps(1, 1));
const live = run({ status: "in_progress", conclusion: null });

test("only a running release started by CI or a tag counts", () => {
  assert.equal(activeReleaseRun([run({})]), null);
  assert.equal(activeReleaseRun([run({ status: "in_progress", event: "workflow_dispatch" })]), null);
  assert.equal(activeReleaseRun([run({ id: 7, status: "queued", event: "push" })]).id, 7);
  assert.equal(activeReleaseRun(null), null);
});

test("typical length is the median of recent real builds, ignoring no-op runs", () => {
  const runs = [
    run({ updated_at: at(0.2) }),
    run({ updated_at: at(20) }), run({ updated_at: at(30) }), run({ updated_at: at(44) }),
    run({ conclusion: "failure", updated_at: at(5) }),
  ];
  assert.equal(typicalBuildMs(runs), 30 * MIN);
  assert.equal(typicalBuildMs([]), DEFAULT_BUILD_MS);
});

test("job progress comes from GitHub's completed steps", () => {
  assert.equal(jobFraction(job("build (macos)", "in_progress", null, steps(9, 23))), 9 / 23);
  assert.equal(jobFraction(job("build", "queued")), 0);
  assert.equal(jobFraction(ok("x")), 1);
});

test("percentage is workflow-step progress, not elapsed time", () => {
  // The live v0.3.75 shape: Linux 24/24, Windows 24/24, macOS 9/23, publish waiting.
  const jobs = [ok("prepare"), ok("build (ubuntu)"), ok("build (windows)"),
    job("build (macos)", "in_progress", null, steps(9, 23)), job("publish", "queued")];
  const early = buildProgress(live, jobs, 30 * MIN, Date.parse(at(1)));
  const late = buildProgress(live, jobs, 30 * MIN, Date.parse(at(90)));
  assert.equal(early.percent, Math.floor(5 + 85 * (2 + 9 / 23) / 3));
  assert.equal(late.percent, early.percent, "time passing alone never moves the bar");
  assert.equal(early.stage, "building");
  assert.match(early.label, /2 of 3 installers built/);
  assert.match(late.label, /taking longer than recent builds/);
  assert.equal(buildProgress(live, null, 30 * MIN, Date.parse(at(0))).percent, 1);
});

test("all installers built means publishing, capped below 100 until publish finishes", () => {
  const built = [ok("prepare"), ok("build (ubuntu)"), ok("build (windows)"), ok("build (macos)")];
  const publishing = buildProgress(live, [...built, job("publish", "in_progress", null, steps(9, 10))]);
  assert.equal(publishing.stage, "publishing");
  assert.equal(publishing.percent, ACTIVE_CAP);
  assert.equal(buildProgress(live, [...built, ok("publish")]).percent, 100);
});

test("failures show a failed state instead of disappearing", () => {
  const jobs = [ok("prepare"), ok("build (ubuntu)"), job("build (windows)", "completed", "failure"), job("build (macos)")];
  const midRun = buildProgress(live, jobs);
  assert.equal(midRun.stage, "failed");
  assert.match(midRun.label, /failed/);
  const ended = buildProgress(run({ conclusion: "cancelled" }), [ok("prepare"), ok("build (a)"), job("build (b)", "completed", "cancelled")]);
  assert.equal(ended.stage, "failed");
  assert.doesNotMatch(ended.label, /min left/);
});

test("no emblem when nothing will be built", () => {
  const skipped = [ok("prepare"), job("build", "completed", "skipped")];
  assert.equal(installerJobs(skipped), null);
  assert.equal(buildProgress(live, skipped), null);
  assert.ok(buildProgress(live, [job("prepare", "in_progress", null, steps(2, 6))]));
  assert.equal(buildProgress(null, null), null);
});

test("the time a running build has left is a number, and absent once it is over or overdue", async () => {
  const { buildTimeLeftMs } = await import("../src/release-build.mjs");
  const start = Date.parse("2026-12-22T21:43:00Z");
  const run = { status: "in_progress", run_started_at: "2026-12-22T21:43:00Z" };
  assert.equal(buildTimeLeftMs(run, 30 * 60_000, start + 20 * 60_000), 10 * 60_000);
  assert.equal(buildTimeLeftMs(run, 30 * 60_000, start + 31 * 60_000), null, "longer than recent builds: no estimate");
  assert.equal(buildTimeLeftMs({ status: "completed", run_started_at: "2026-12-22T21:43:00Z" }, 30 * 60_000, start), null);
  assert.equal(buildTimeLeftMs({ status: "in_progress" }, 30 * 60_000, start), null, "no start time");
  assert.equal(buildTimeLeftMs(null), null);
});
