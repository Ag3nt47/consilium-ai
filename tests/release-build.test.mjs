import test from "node:test";
import assert from "node:assert/strict";
import { activeReleaseRun, buildProgress, typicalBuildMs, installerJobs, DEFAULT_BUILD_MS, BUILDING_CAP, PUBLISHING_PERCENT } from "../src/release-build.mjs";

const MIN = 60_000;
const at = (m) => new Date(Date.UTC(2026, 11, 12, 19, 0) + m * MIN).toISOString();
const run = (over) => ({ id: 1, event: "workflow_run", status: "completed", conclusion: "success", run_started_at: at(0), updated_at: at(30), ...over });
const job = (name, status = "in_progress", conclusion = null) => ({ name, status, conclusion });
const builds = (done) => [
  job("prepare", "completed", "success"),
  ...["build (ubuntu)", "build (windows)", "build (macos)"].map((n, i) => i < done ? job(n, "completed", "success") : job(n)),
];

test("only a running release started by CI or a tag counts", () => {
  assert.equal(activeReleaseRun([run({})]), null);
  assert.equal(activeReleaseRun([run({ status: "in_progress", event: "workflow_dispatch" })]), null);
  assert.equal(activeReleaseRun([run({ id: 7, status: "queued", event: "push" })]).id, 7);
  assert.equal(activeReleaseRun(null), null);
});

test("typical length is the median of recent real builds, ignoring no-op runs", () => {
  const runs = [
    run({ updated_at: at(0.2) }), // "already published" no-op
    run({ updated_at: at(20) }), run({ updated_at: at(30) }), run({ updated_at: at(44) }),
    run({ conclusion: "failure", updated_at: at(5) }),
  ];
  assert.equal(typicalBuildMs(runs), 30 * MIN);
  assert.equal(typicalBuildMs([]), DEFAULT_BUILD_MS);
});

test("progress follows elapsed time and is capped until the run finishes", () => {
  const live = run({ status: "in_progress" });
  assert.equal(buildProgress(live, builds(0), 30 * MIN, Date.parse(at(15))).percent, 50);
  const late = buildProgress(live, builds(0), 30 * MIN, Date.parse(at(90)));
  assert.equal(late.percent, BUILDING_CAP);
  assert.match(late.label, /longer than usual/);
  assert.equal(buildProgress(live, null, 30 * MIN, Date.parse(at(0))).percent, 1);
});

test("finished installers raise the floor, and all built means publishing", () => {
  const live = run({ status: "in_progress" });
  const two = buildProgress(live, builds(2), 30 * MIN, Date.parse(at(3)));
  assert.equal(two.percent, 60);
  assert.match(two.label, /2 of 3 installers built/);
  const all = buildProgress(live, builds(3), 30 * MIN, Date.parse(at(25)));
  assert.equal(all.stage, "publishing");
  assert.equal(all.percent, PUBLISHING_PERCENT);
});

test("no emblem when nothing will be built or an installer failed", () => {
  const live = run({ status: "in_progress" });
  const skipped = [job("prepare", "completed", "success"), job("build", "completed", "skipped")];
  assert.equal(installerJobs(skipped), null);
  assert.equal(buildProgress(live, skipped, 30 * MIN, Date.parse(at(1))), null);
  const failed = [...builds(1).slice(0, 2), job("build (windows)", "completed", "failure"), job("build (macos)")];
  assert.equal(buildProgress(live, failed, 30 * MIN, Date.parse(at(10))), null);
  // Prepare still running: the build is coming, so show it.
  assert.ok(buildProgress(live, [job("prepare")], 30 * MIN, Date.parse(at(0))));
  assert.equal(buildProgress(null, null), null);
});
