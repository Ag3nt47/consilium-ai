import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { markCleaned, runCleanup } from "../scripts/clean.mjs";

const GiB = 1024 ** 3;
const hour = 60 * 60 * 1000;

function ownedTemp(parent, suffix, body) {
  const path = join(parent, "consilium-" + suffix);
  mkdirSync(path, { mode: 0o700 });
  const marker = join(path, ".consilium-temp-owner");
  writeFileSync(marker, "io.github.ag3nt47.consilium\n", { mode: 0o600 });
  writeFileSync(join(path, "payload.txt"), body);
  return { path, bytes: statSync(path).size + statSync(marker).size + Buffer.byteLength(body) };
}

function fixture(t) {
  const home = realpathSync.native(mkdtempSync(join(tmpdir(), "cleanup-status-fixture-")));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const root = join(home, "checkout");
  const data = join(home, "data");
  const scratch = join(home, "temp");
  for (const dir of [root, data, scratch]) mkdirSync(dir);
  const file = join(data, "cleanup-status.json");
  const read = () => JSON.parse(readFileSync(file, "utf8"));
  const starts = [];
  const samples = [33 * GiB, 34 * GiB];
  const moved = [];
  const opts = {
    customRootDir: root, customDataDir: data, customTmpDirs: [scratch],
    customProcessList: "", customWorktrees: [], nowMs: Date.now() + 2 * hour,
    statfs: () => ({ bavail: samples.shift(), bsize: 1 }),
    git: () => "", // Only the synthetic checkout has generated output.
    startLog: () => starts.push(read()),
    remove(path) {
      // A successful test removal just moves a fixture out of the scan.
      moved.push({ path, status: read() });
      renameSync(path, join(home, "moved-" + moved.length));
    },
  };
  function update() {
    writeFileSync(join(data, "last-version.txt"), "1.2.4");
    writeFileSync(join(data, "clean-observed-version.txt"), "1.2.3");
  }
  return { root, data, scratch, file, read, starts, moved, opts, samples, update };
}

test("one running snapshot covers both scheduled passes and keeps paths out of app status", t => {
  const f = fixture(t);
  f.update();
  mkdirSync(join(f.root, "dist"));
  writeFileSync(join(f.root, "dist", "private.txt"), "abc");
  const temporary = ownedTemp(f.scratch, "private", "defg");
  // A checkout scan counts the directory entry itself. Its size varies by filesystem.
  const expectedBytes = statSync(join(f.root, "dist")).size + 3 + temporary.bytes;
  const outcome = runCleanup({ ...f.opts, longRun: true, days: 2 });
  assert.equal(outcome.result.count, 2);
  assert.equal(outcome.result.totalBytes, expectedBytes);
  assert.equal(f.starts.length, 1);
  const [start] = f.starts;
  assert.match(start.runId, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  assert.ok(Number.isSafeInteger(start.startedAt) && start.startedAt > 0);
  assert.deepEqual(start, {
    version: 1, runId: start.runId, state: "running", reason: "first",
    startedAt: start.startedAt, finishedAt: null, freeBefore: 33 * GiB, freeAfter: null,
    reclaimedBytes: null, removedCount: null,
    drive: process.platform === "win32" ? f.data.match(/^[A-Za-z]:/)?.[0].toUpperCase() ?? null : null,
  });
  assert.deepEqual(f.moved.map(item => item.status), [start, start]);
  const end = f.read();
  assert.ok(Number.isSafeInteger(end.finishedAt) && end.finishedAt >= start.startedAt);
  assert.deepEqual(end, {
    ...start, state: "finished", finishedAt: end.finishedAt,
    freeAfter: 34 * GiB, reclaimedBytes: expectedBytes, removedCount: 2,
  });
  assert.deepEqual(readdirSync(f.data).filter(name => name.startsWith("cleanup-status")), ["cleanup-status.json"]);
});

test("empty runs still finish and replace the previous record even when disk statistics are unavailable", t => {
  const f = fixture(t);
  const opts = { ...f.opts, statfs: () => { throw new Error("no disk statistics"); } };
  runCleanup(opts);
  const first = f.read();
  assert.equal(first.reason, "requested");
  assert.equal(first.state, "finished");
  assert.equal(first.freeBefore, null);
  assert.equal(first.freeAfter, null);
  assert.equal(first.removedCount, 0);
  assert.equal(first.reclaimedBytes, 0);
  runCleanup({ ...opts, postUpdate: true });
  assert.equal(f.read().reason, "post-update");
  assert.notEqual(f.read().runId, first.runId);
  assert.deepEqual(readdirSync(f.data), ["cleanup-status.json"]);
});

test("post-update-only, interval and low-space runs retain the trigger through completion", t => {
  const f = fixture(t);
  const scheduled = { ...f.opts, longRun: true, days: 2 };
  markCleaned(f.data);
  f.update();
  runCleanup(scheduled);
  assert.equal(f.read().reason, "post-update");
  markCleaned(f.data, Date.now() - 3 * 24 * hour);
  f.samples.push(30 * GiB, 30 * GiB);
  runCleanup(scheduled);
  assert.equal(f.read().reason, "interval");
  markCleaned(f.data, Date.now() - 13 * hour);
  f.samples.push(10 * GiB, 9 * GiB);
  runCleanup(scheduled);
  assert.equal(f.read().reason, "low-disk");
  assert.equal(f.read().freeAfter, 9 * GiB);
  assert.equal(f.read().reclaimedBytes, 0);
  assert.deepEqual(f.starts.map(s => s.reason), ["post-update", "interval", "low-disk"]);
});

test("a failed item leaves a failed terminal record with only confirmed removals", t => {
  const f = fixture(t);
  const first = ownedTemp(f.scratch, "stage-1", "1234");
  const second = ownedTemp(f.scratch, "stage-2", "123456");
  const outcome = runCleanup({ ...f.opts, remove(path) {
    if (path === first.path) throw new Error("private fixture failure");
    f.opts.remove(path);
  } });
  assert.equal(outcome.result.count, 1);
  const end = f.read();
  assert.equal(end.state, "failed");
  assert.equal(end.runId, f.moved[0].status.runId);
  assert.equal(end.removedCount, 1);
  assert.equal(end.reclaimedBytes, second.bytes);
  assert.equal(end.freeAfter, 34 * GiB);
  assert.ok(end.finishedAt >= end.startedAt);
  assert.doesNotMatch(JSON.stringify(end), /private|stage-|fixture/);
});

test("a thrown scan error finalizes a started run without swallowing the error", t => {
  const f = fixture(t);
  assert.throws(() => runCleanup({ ...f.opts, customProcessList() {
    assert.equal(f.read().state, "running");
    throw new Error("scan failed");
  } }), /scan failed/);
  assert.equal(f.read().state, "failed");
  assert.equal(f.read().removedCount, 0);
  assert.equal(f.read().freeAfter, 34 * GiB);
});

test("deferral, not due, preflight errors and previews do not replace the last notification", t => {
  const f = fixture(t);
  writeFileSync(f.file, "previous");
  const scheduled = { ...f.opts, longRun: true, days: 2 };
  markCleaned(f.data);
  assert.equal(runCleanup(scheduled), null);
  f.update();
  assert.equal(runCleanup({ ...scheduled, customProcessList: "cargo cargo build" }), null);
  assert.equal(runCleanup({ ...scheduled, customProcessList() { throw new Error("before run"); } }), null);
  runCleanup({ ...scheduled, dryRun: true });
  runCleanup({ ...f.opts, dryRun: true });
  assert.deepEqual(f.starts, []);
  assert.equal(readFileSync(f.file, "utf8"), "previous");
});

test("the CLI reports and rejects invalid arguments without starting cleanup", t => {
  const f = fixture(t);
  const scripts = join(f.root, "scripts");
  mkdirSync(scripts);
  for (const name of ["clean.mjs", "clean-builds.mjs", "clean-chat-workspaces.mjs", "clean-worktrees.mjs"]) {
    copyFileSync(new URL(`../scripts/${name}`, import.meta.url), join(scripts, name));
  }
  const script = join(scripts, "clean.mjs");
  for (const [args, code] of [[["--report"], 0], [["--if-due", "0"], 2], [["--post-update", "--notify"], 2]]) {
    const result = spawnSync(process.execPath, [script, ...args], {
      cwd: f.root, env: { ...process.env, CONSILIUM_DATA: f.data }, encoding: "utf8", windowsHide: true,
    });
    assert.equal(result.status, code, result.stderr);
    assert.equal(existsSync(f.file), false);
  }
});

test("failure to publish app status does not block the cleaner or leave temporary files", t => {
  const f = fixture(t);
  mkdirSync(f.file);
  const artifact = ownedTemp(f.scratch, "stage-a", "123");
  const result = runCleanup({ ...f.opts, remove(path) { renameSync(path, join(f.root, "saved")); } });
  assert.equal(result.result.totalBytes, artifact.bytes);
  assert.deepEqual(readdirSync(f.data), ["cleanup-status.json"]);
  assert.deepEqual(readdirSync(f.file), []);
});
