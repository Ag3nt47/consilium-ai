// Where the time of a release and an update goes, worked out from GitHub's records and the notes
// the updater keeps. The rare shapes are the point: a skipped step, a second attempt, no cache.
import assert from "node:assert/strict";
import test from "node:test";
import { byPlatform, duration, findings, latestStagedInstaller, middle, releaseRun, updateRow } from "../src/features/release-times/timing.mjs";

const time = (minute) => new Date(Date.parse("2026-01-10T08:00:00Z") + minute * 60_000).toISOString().replace(".000Z", "Z");
const build = (platform, runner, began, ended, { save = 1, asked = began, bundle = ended - began - 3 } = {}) => ({
  name: `build (${platform})`, result: "success", runner, asked: time(asked), began: time(began), ended: time(ended), steps: [
    // Skipped, and before the real one, as the workflow has it.
    { name: "Build preview bundles", began: time(began), ended: time(began) },
    { name: "Run tauri-apps/tauri-action@v0", began: time(began + 2), ended: time(began + 2 + bundle) },
    { name: "Post Run Swatinem/rust-cache@v2", began: time(ended), ended: new Date(Date.parse(time(ended)) + save * 1000).toISOString() },
  ],
});
const plain = (name, began, ended) => ({ name, result: "success", runner: "ubuntu-latest", asked: time(began), began: time(began), ended: time(ended), steps: [] });
const run = (id, mac, more = {}) => ({
  id, sha: `s${id}`, attempt: 1, created: time(0), ended: time(mac + 12), ...more,
  jobs: [plain("prepare", 9, 10), build("macos-26-intel", more.runner ?? "macos-26-intel", 11, 11 + mac, { save: more.save ?? 1 }), build("windows-latest", "windows-latest", 11, 24), build("ubuntu-22.04", "ubuntu-22.04", 12, 20, { asked: 11 }), plain("publish", 11 + mac, 12 + mac)],
});

test("a release says how long it waited, what was built last, and how long the others stood ready", () => {
  const found = releaseRun(run(1, 50), [{ version: "1.0.1", published: time(62), sha: "s1" }]);
  assert.deepEqual([found.version, found.waited, found.build, found.total, found.slowest, found.heldUp], ["1.0.1", 540, 51 * 60, 62 * 60, "macOS", 37 * 60]);
  const linux = found.builds.find((job) => job.platform === "Linux");
  assert.deepEqual([linux.queue, linux.took, linux.bundle, linux.cache], [60, 480, 300, "reused"], "a skipped step of 0 s does not hide the real one");
});

test("a second attempt claims no time it cannot know", () => {
  const found = releaseRun(run(2, 30, { attempt: 2, runner: "macos-26" }));
  assert.equal(found.slowest, null);
  assert.deepEqual([found.waited, found.build, found.total, found.heldUp], [null, null, null, null]);
  assert.equal(found.builds.length, 3, "its builds still count as builds");
  const carried = { ...run(3, 30), jobs: [build("windows-latest", "windows-latest", 5, 20, { asked: 90 })] };
  assert.equal(releaseRun(carried).builds[0].queue, null, "a job that began before it was asked for");
});

test("the same platform is compared by machine and by whether the cache was reused", () => {
  const runs = [releaseRun(run(1, 50)), releaseRun(run(2, 75, { save: 90 })), releaseRun(run(3, 30, { attempt: 2, runner: "macos-26", save: 90 }))];
  const intel = byPlatform(runs).find((row) => row.runner === "macos-26-intel");
  assert.deepEqual([intel.count, intel.reused, intel.reusedCount, intel.rebuilt, intel.rebuiltCount], [2, 47 * 60, 1, 72 * 60, 1]);
  const said = findings(runs).join("\n");
  assert.match(said, /macOS was built last in each of 2 whole runs/);
  assert.match(said, /macos-26-intel: 47 min with the build cache reused \(1\), 1 h 12 min when it had to be rebuilt \(1\)/);
  assert.match(said, /macOS took 27 min on macos-26 \(1\) and 1 h 12 min on macos-26-intel \(2\)/);
  assert.deepEqual(findings([]), [], "nothing measured, nothing said");
});

test("an update counts from its release, and what was not noted is not known", () => {
  const minute = (at) => Date.parse(time(at));
  const whole = { version: "1.0.1", from: "1.0.0", os: "linux", began: minute(70), loaded: minute(71), staged: minute(71.5), installing: minute(90), running: minute(91), bytes: 5, failed: false };
  const releases = [{ version: "1.0.1", published: time(62), sha: "s1" }];
  assert.deepEqual(Object.values(updateRow(whole, releases)).slice(6), [480, 60, 30, 18.5 * 60, 60, 29 * 60]);
  assert.deepEqual([updateRow(whole).noticed, updateRow(whole).total], [null, 21 * 60]);
  const cut = updateRow({ ...whole, staged: null, installing: null, running: null, failed: true }, releases);
  assert.deepEqual([cut.load, cut.stage, cut.waited, cut.restart, cut.total, cut.failed], [60, null, null, null, null, true]);
  assert.equal(updateRow({ ...whole, began: minute(60) }, releases).noticed, null, "loaded from the draft before it was published");
});

test("times are said the way people say them", () => {
  assert.deepEqual([duration(null), duration(0), duration(59), duration(60), duration(3_599), duration(3_720)], ["Not known", "0 s", "59 s", "1 min", "1 h 0 min", "1 h 2 min"]);
  assert.deepEqual([middle([]), middle([null, 5]), middle([9, 1, 5])], [null, 5, 5]);
});

function checkedRun() {
  const sample = run(4, 20);
  const mac = sample.jobs[1];
  mac.steps.push({ name: "Verify universal macOS installer on Apple silicon", began: time(30), ended: time(30.5) });
  // Windows finishes after Apple silicon. The Intel job waits for Windows too.
  sample.jobs[2].ended = time(33);
  const intel = plain("verify-intel", 35, 39);
  intel.steps.push({ name: "Verify universal macOS installer on Intel", began: time(37), ended: time(38) });
  sample.jobs.splice(-1, 1, intel, plain("publish", 39, 40));
  sample.ended = time(40);
  return sample;
}

test("Intel wait starts after the last platform, with no double counting in build statistics", () => {
  const row = releaseRun(checkedRun());
  assert.deepEqual(row.checks, { appleCheck: 30, intelCheck: 60, intelWait: 120, intelJob: 240, afterBuilds: 360 });
  assert.deepEqual([row.slowest, row.build, row.total, byPlatform([row]).length], ["Windows", 23 * 60, 40 * 60, 3]);
  assert.match(findings([row]).join(" "), /Intel verification finished 6 min after the last build/);
  assert.equal(releaseRun(run(1, 30)).checks, null);
});

test("previews never inherit a published version from another run on the same commit", () => {
  const sample = checkedRun();
  sample.jobs.at(-1).result = "skipped";
  const row = releaseRun(sample, [{ version: "1.0.4", sha: sample.sha, published: time(60) }]);
  assert.deepEqual([row.published, row.version, row.total, row.checks.intelJob], [null, null, null, 240]);
  assert.doesNotMatch(findings([row]).join(" "), /published/);
});

test("retries, missing platforms and reversed clocks cannot establish a verification delay", () => {
  for (const change of [
    (sample) => { sample.attempt = 2; },
    (sample) => { sample.jobs[3].ended = null; },
    (sample) => { sample.jobs[4].began = time(32); },
    (sample) => { sample.jobs[4].ended = time(34); },
    (sample) => { sample.jobs[4].result = "skipped"; },
  ]) {
    const sample = checkedRun();
    change(sample);
    assert.equal(releaseRun(sample).checks.afterBuilds, null);
  }
  const sample = checkedRun();
  sample.jobs[4].steps[0].ended = time(37);
  assert.equal(releaseRun(sample).checks.intelCheck, null);
});

test("partial build records cannot establish the last installer or how long others waited", () => {
  for (const change of [
    (sample) => { sample.jobs[2].ended = null; }, // The actual last finisher is unknown.
    (sample) => { sample.jobs[1].ended = "unreadable"; },
    (sample) => { sample.jobs[3].began = time(21); }, // Ends at minute 20.
    (sample) => { sample.jobs[3].result = "skipped"; },
    (sample) => { sample.jobs[3] = { ...sample.jobs[2] }; }, // Two Windows rows, no Linux.
    (sample) => { sample.jobs.splice(1, 0, { ...sample.jobs[1] }); },
  ]) {
    const sample = checkedRun();
    change(sample);
    const row = releaseRun(sample);
    assert.deepEqual([row.build, row.slowest, row.heldUp], [null, null, null]);
    assert.deepEqual([row.checks.intelWait, row.checks.afterBuilds], [null, null]);
    assert.deepEqual([row.total, row.checks.intelCheck, row.checks.intelJob], [2400, 60, 240]);
    assert.ok(row.builds.some((job) => job.took !== null));
    assert.doesNotMatch(findings([row]).join(" "), /built last|other installers|after the last build/);
  }
});

test("an incomplete publication does not skew the comparison of whole releases", () => {
  const partial = checkedRun();
  partial.jobs[2].ended = null;
  const measured = releaseRun(checkedRun());
  const said = findings([releaseRun(partial), measured]).join(" ");
  assert.match(said, /Windows was built last in the one whole run/);
  assert.match(said, /other installers stood ready 2 min before it/);
});

test("the latest staged installer reports one download's version, size and completion time", () => {
  const first = { version: "1.0.1", began: 100, loaded: 140, staged: 160, bytes: 80_000_000, failed: false };
  const next = { version: "1.0.2", began: 200, loaded: 235, staged: 240, bytes: 121_000_000, failed: false };
  const failed = { version: "1.0.3", began: 300, loaded: 310, staged: null, bytes: 125_000_000, failed: true };
  const expected = { version: "1.0.2", bytes: 121_000_000, loaded: 235 };
  // Native history appends attempts. The demo supplies the opposite order.
  assert.deepEqual(latestStagedInstaller(Object.freeze([first, next, failed])), expected);
  assert.deepEqual(latestStagedInstaller([failed, next, first]), expected);
  const retry = { ...next, began: 400, loaded: 450, staged: 470, bytes: 124_000_000 };
  assert.deepEqual(latestStagedInstaller([first, next, failed, retry]),
    { version: "1.0.2", bytes: 124_000_000, loaded: 450 });
});

test("a payload without a valid completed download and staging record is not an installer", () => {
  const base = { version: "1.0.1", began: 10, loaded: 20, staged: 25, bytes: 90_000_000, failed: false };
  assert.equal(latestStagedInstaller([]), null);
  for (const patch of [
    { bytes: null }, { bytes: 0 }, { bytes: -1 }, { loaded: null }, { loaded: -1 },
    { loaded: Number.MAX_SAFE_INTEGER, staged: Number.MAX_SAFE_INTEGER },
    { failed: true }, { staged: null }, { staged: 19 }, { staged: Number.MAX_SAFE_INTEGER },
  ]) {
    assert.equal(latestStagedInstaller([{ ...base, ...patch }]), null);
  }
});
