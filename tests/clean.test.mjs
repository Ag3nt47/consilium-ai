// Tests for scripts/clean.mjs: verify safe detection and removal of temporary files and workspaces.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { cleanupNote, combineCleanupResults, findCleanableTargets, runClean, runScheduledPostUpdate } from "../scripts/clean.mjs";
import { runGit } from "../scripts/clean-worktrees.mjs";

const markerName = ".consilium-temp-owner";
const markerText = "io.github.ag3nt47.consilium\n";

function ownedTemp(parent, name, old = false) {
  const dir = join(parent, name);
  mkdirSync(dir, { mode: 0o700 });
  const marker = join(dir, markerName);
  const payload = join(dir, "payload.txt");
  writeFileSync(marker, markerText, { mode: 0o600 });
  writeFileSync(payload, "temporary");
  if (old) {
    const at = (Date.now() - 2 * 60 * 60 * 1000) / 1000;
    for (const path of [marker, payload, dir]) utimesSync(path, at, at);
  }
  return dir;
}

test("identifies only marked temporary directories, never a matching filename alone", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-clean-tmp-"));
  const fakeData = mkdtempSync(join(tmpdir(), "consilium-test-clean-data-"));
  const fakeRoot = mkdtempSync(join(tmpdir(), "consilium-test-clean-root-"));

  try {
    const owned = ownedTemp(fakeTmp, "consilium-owned", true);
    // Even old names used by previous stages and other applications are protected.
    mkdirSync(join(fakeTmp, "c0311"));
    writeFileSync(join(fakeTmp, "c0311", "test.txt"), "build");
    writeFileSync(join(fakeTmp, "stage0311.log"), "log content");
    writeFileSync(join(fakeTmp, "stage-ui-after0311.sh"), "#!/bin/sh");
    mkdirSync(join(fakeTmp, "consilium-screenshots"));
    mkdirSync(join(fakeTmp, "reaper-99999"));

    // Make timestamps old so idle check passes
    const oldTime = (Date.now() - 3600 * 1000) / 1000;
    utimesSync(join(fakeTmp, "c0311", "test.txt"), oldTime, oldTime);
    utimesSync(join(fakeTmp, "c0311"), oldTime, oldTime);
    utimesSync(join(fakeTmp, "stage0311.log"), oldTime, oldTime);
    utimesSync(join(fakeTmp, "stage-ui-after0311.sh"), oldTime, oldTime);
    utimesSync(join(fakeTmp, "consilium-screenshots"), oldTime, oldTime);
    utimesSync(join(fakeTmp, "reaper-99999"), oldTime, oldTime);

    // Unrelated files that must NOT be touched
    writeFileSync(join(fakeTmp, "important_notes.txt"), "keep this");
    mkdirSync(join(fakeTmp, "other-app-dir"));

    // Matching repo artifacts
    mkdirSync(join(fakeRoot, "dist"));
    writeFileSync(join(fakeRoot, "dist", "index.html"), "<html></html>");

    const targets = findCleanableTargets({
      customTmpDirs: [fakeTmp],
      customDataDir: fakeData,
      customRootDir: fakeRoot,
      buildActive: false,
      turnActive: false,
    });

    const targetPaths = targets.map((t) => t.path);
    assert.deepEqual(targetPaths.filter(p => dirname(p) === fakeTmp), [owned]);
    assert.ok(targetPaths.some((p) => p.endsWith("dist")));

    // Unrelated files must NOT be in targets
    assert.ok(!targetPaths.some((p) => p.endsWith("important_notes.txt")));
    assert.ok(!targetPaths.some((p) => p.endsWith("other-app-dir")));
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
    rmSync(fakeData, { recursive: true, force: true });
    rmSync(fakeRoot, { recursive: true, force: true });
  }
});

function tempFixture(t) {
  const root = mkdtempSync(join(tmpdir(), "cleanup-ownership-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return { root, opts: {
    customRootDir: root, customDataDir: root, customTmpDirs: [root],
    customProcessList: "", force: true,
  } };
}

test("force keeps loose artifacts, unmarked directories and invalid or shared markers", t => {
  const { root, opts } = tempFixture(t);
  writeFileSync(join(root, "stage-build.log"), "keep");
  writeFileSync(join(root, "consilium-notes"), markerText);
  mkdirSync(join(root, "consilium-unmarked"));
  const invalid = ownedTemp(root, "consilium-wrong");
  writeFileSync(join(invalid, markerName), markerText.toUpperCase());
  const extra = ownedTemp(root, "consilium-extra");
  writeFileSync(join(extra, markerName), markerText + "extra");
  const linked = ownedTemp(root, "consilium-linked");
  linkSync(join(linked, markerName), join(root, "shared-marker"));
  const shared = ownedTemp(root, "consilium-shared");
  linkSync(join(shared, "payload.txt"), join(root, "shared-data"));
  assert.deepEqual(findCleanableTargets(opts), []);
});

test("force keeps directory, marker and nested symlinks", { skip: process.platform === "win32" }, t => {
  const { root, opts } = tempFixture(t);
  const other = ownedTemp(root, "other-app");
  symlinkSync(other, join(root, "consilium-alias"));
  const linked = join(root, "consilium-linked");
  mkdirSync(linked, { mode: 0o700 });
  symlinkSync(join(other, markerName), join(linked, markerName));
  const nested = ownedTemp(root, "consilium-nested");
  symlinkSync(other, join(nested, "nested"));
  assert.deepEqual(findCleanableTargets(opts), []);
});

test("rechecks ownership, contents and activity just before removing a marked directory", t => {
  for (const change of ["marker", "directory", "payload", "cargo cargo build", "node node --test", "consilium consilium", null]) {
    const { root, opts } = tempFixture(t);
    const work = ownedTemp(root, "consilium-owned", true);
    let calls = 0, removals = 0;
    const result = runClean({ ...opts, remove() { removals++; }, customProcessList() {
      if (calls++ === 0) return "";
      if (change === "marker") {
        renameSync(join(work, markerName), join(root, "before"));
        writeFileSync(join(work, markerName), markerText, { mode: 0o600 });
      } else if (change === "directory") {
        renameSync(work, join(root, "before"));
        ownedTemp(root, "consilium-owned", true);
      } else if (change === "payload") {
        writeFileSync(join(work, "payload.txt"), "updated");
      } else {
        return change;
      }
      return "";
    } });
    assert.deepEqual(result.targets.map(item => item.path), [work]);
    assert.equal(removals, 0, String(change));
    assert.equal(result.count, 0);
    assert.ok(existsSync(work));
  }
});

test("respects minimum idle age unless force is passed", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-age-tmp-"));
  try {
    const activeFile = ownedTemp(fakeTmp, "consilium-active");

    // Fresh file (modified right now) should be skipped by default
    const freshTargets = findCleanableTargets({
      customTmpDirs: [fakeTmp],
      customDataDir: fakeTmp,
      customRootDir: fakeTmp,
      force: false,
      minAgeMs: 60 * 1000,
      buildActive: false,
      turnActive: false,
    });
    assert.ok(!freshTargets.some((t) => t.path === activeFile));

    // With force: true, it is included
    const forcedTargets = findCleanableTargets({
      customTmpDirs: [fakeTmp],
      customDataDir: fakeTmp,
      customRootDir: fakeTmp,
      force: true,
      buildActive: false,
      turnActive: false,
    });
    assert.ok(forcedTargets.some((t) => t.path === activeFile));
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
  }
});

test("dry-run reports targets without deleting them", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-dry-tmp-"));
  try {
    const artifact = ownedTemp(fakeTmp, "consilium-sign-a12345");

    const res = runClean({
      dryRun: true,
      force: true,
      customTmpDirs: [fakeTmp],
      customDataDir: fakeTmp,
      customRootDir: fakeTmp,
      buildActive: false,
      turnActive: false,
    });

    assert.ok(existsSync(artifact), "File must still exist after dry-run");
    assert.ok(res.targets.some((t) => t.path === artifact));
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
  }
});

test("runClean deletes matching artifacts and leaves unrelated files", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-run-tmp-"));
  try {
    const artifact = ownedTemp(fakeTmp, "consilium-sign-a12345");
    const unrelated = join(fakeTmp, "user_work.txt");
    writeFileSync(unrelated, "hello");

    const res = runClean({
      dryRun: false,
      force: true,
      customTmpDirs: [fakeTmp],
      customDataDir: fakeTmp,
      customRootDir: fakeTmp,
      buildActive: false,
      turnActive: false,
    });

    assert.ok(!existsSync(artifact), "Matching artifact should be deleted");
    assert.ok(existsSync(unrelated), "Unrelated file must be preserved");
    assert.ok(res.count >= 1);
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
  }
});

test("preserves live builds, AI workspaces, updates, and capacity locks", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-active-tmp-"));
  const fakeData = mkdtempSync(join(tmpdir(), "consilium-test-active-data-"));
  const fakeRoot = mkdtempSync(join(tmpdir(), "consilium-test-active-root-"));
  try {
    const buildDir = ownedTemp(fakeTmp, "consilium-sign-a12345", true);
    const turnDir = ownedTemp(fakeTmp, "consilium-11111111-1111-1111-1111-111111111111", true);
    const updateTmp = join(fakeData, "update", "next.tmp");
    mkdirSync(updateTmp, { recursive: true });
    mkdirSync(join(fakeData, "agent-slots"));
    writeFileSync(join(fakeData, "agent-slots", "0"), "capacity lock");
    mkdirSync(join(fakeRoot, "dist"));
    const old = (Date.now() - 2 * 60 * 60 * 1000) / 1000;
    for (const path of [buildDir, turnDir, updateTmp]) utimesSync(path, old, old);

    const targets = findCleanableTargets({
      all: true,
      customTmpDirs: [fakeTmp],
      customDataDir: fakeData,
      customRootDir: fakeRoot,
      buildActive: true,
      turnActive: true,
    });
    const paths = targets.map((item) => item.path);
    assert.ok(!paths.includes(buildDir));
    assert.ok(!paths.includes(turnDir));
    assert.ok(!paths.includes(updateTmp));
    assert.ok(!paths.includes(join(fakeData, "agent-slots", "0")));
    assert.ok(!paths.includes(join(fakeRoot, "dist")));
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
    rmSync(fakeData, { recursive: true, force: true });
    rmSync(fakeRoot, { recursive: true, force: true });
  }
});

test("counts only successful deletions as reclaimed space", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-failure-tmp-"));
  try {
    const artifact = ownedTemp(fakeTmp, "consilium-failure");
    const result = runClean({
      force: true,
      customTmpDirs: [fakeTmp],
      customDataDir: fakeTmp,
      customRootDir: fakeTmp,
      buildActive: false,
      turnActive: false,
      remove: () => {
        throw new Error("simulated failure");
      },
    });
    assert.equal(result.count, 0);
    assert.equal(result.totalBytes, 0);
    assert.ok(existsSync(artifact));
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
  }
});

test("detects a real stage process without matching future shell text", () => {
  const fakeTmp = mkdtempSync(join(tmpdir(), "consilium-test-process-tmp-"));
  const fakeData = mkdtempSync(join(tmpdir(), "consilium-test-process-data-"));
  const fakeRoot = mkdtempSync(join(tmpdir(), "consilium-test-process-root-"));
  try {
    const buildDir = ownedTemp(fakeTmp, "consilium-sign-a12345", true);
    const old = (Date.now() - 2 * 60 * 60 * 1000) / 1000;
    utimesSync(buildDir, old, old);
    const common = {
      customTmpDirs: [fakeTmp],
      customDataDir: fakeData,
      customRootDir: fakeRoot,
      turnActive: false,
    };
    assert.ok(
      findCleanableTargets({
        ...common,
        customProcessList: "bash /bin/bash -lc 'npm run build later'",
      }).some((item) => item.path === buildDir),
    );
    assert.ok(
      !findCleanableTargets({
        ...common,
        customProcessList: "node /workspace/scripts/stage-update.mjs",
      }).some((item) => item.path === buildDir),
    );
  } finally {
    rmSync(fakeTmp, { recursive: true, force: true });
    rmSync(fakeData, { recursive: true, force: true });
    rmSync(fakeRoot, { recursive: true, force: true });
  }
});

function postUpdateFixture(t) {
  const temp = realpathSync.native(tmpdir());
  const home = realpathSync.native(mkdtempSync(join(temp, "consilium-test-post-update-")));
  assert.equal(dirname(home).toLowerCase(), temp.toLowerCase());
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const root = join(home, "checkout");
  const data = join(home, "profile");
  const scratch = join(home, "system-tmp");
  for (const dir of [root, data, scratch]) mkdirSync(dir);
  runGit(root, ["init", "--quiet"]);
  writeFileSync(join(root, ".gitignore"), "/dist/\n/.build-tmp/\n/test-artifacts/\n/node_modules/\n");
  const nowMs = Date.now();
  function put(base, relative, fresh = false) {
    const path = join(base, relative);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, "fixture");
    if (!fresh) {
      const old = (nowMs - 2 * 60 * 60 * 1000) / 1000;
      for (let current = path; current !== base; current = dirname(current)) {
        utimesSync(current, old, old);
      }
    }
    return path;
  }
  const opts = {
    customRootDir: root,
    customDataDir: data,
    customTmpDirs: [scratch],
    customProcessList: "",
    nowMs,
  };
  return { root, data, scratch, opts, put };
}

test("post-update cleanup only removes idle generated output in its own checkout", (t) => {
  const { root, data, scratch, opts, put } = postUpdateFixture(t);
  const obsolete = [
    put(root, "dist/index.html"),
    put(root, ".build-tmp/browser-progress/result.json"),
    put(root, "node_modules/.vite/cache.js"),
  ];
  const protectedFiles = [
    put(root, "test-artifacts/latest.log", true),
    put(root, "evidence/latest.log"),
    put(data, "update/next/VERSION"),
    put(data, "update/next.tmp/download"),
    put(scratch, "stage-old.log"),
    ownedTemp(scratch, "consilium-sign-a12345", true),
  ];
  const preview = runClean({ ...opts, postUpdate: true, dryRun: true });
  assert.deepEqual(preview.targets.map((item) => item.postUpdateOutput), ["dist", ".build-tmp", "node_modules/.vite"]);
  assert.ok(obsolete.every(existsSync));
  const result = runClean({ ...opts, postUpdate: true });
  assert.equal(result.count, 3);
  assert.ok(obsolete.every((file) => !existsSync(file)));
  assert.ok(protectedFiles.every(existsSync));
});

test("post-update cleanup defers while a build or a test is active", (t) => {
  const { root, opts, put } = postUpdateFixture(t);
  put(root, "test-artifacts/guardian.log");
  for (const customProcessList of [
    null,
    "cargo.exe cargo build",
    'node.exe "C:\\Program Files\\nodejs\\node.exe" "C:\\src\\node_modules\\vite\\bin\\vite.js"',
    "vite /checkout/node_modules/.bin/vite",
    "node.exe node --test tests/clean.test.mjs",
    "node node scripts/check-bluetooth-pairing-ui.mjs",
    "powershell.exe powershell -NoProfile -File scripts/windows-crash-guardian-smoke.ps1",
  ]) {
    assert.deepEqual(findCleanableTargets({ ...opts, postUpdate: true, customProcessList }), []);
  }
  let checks = 0;
  const result = runClean({
    ...opts,
    postUpdate: true,
    customProcessList: () => checks++ === 0 ? "" : "node node --test",
  });
  assert.equal(result.targets.length, 1);
  assert.equal(result.count, 0);
  assert.ok(existsSync(join(root, "test-artifacts", "guardian.log")));
});

test("post-update cleanup preserves tracked files and linked output", (t) => {
  const { root, data, opts, put } = postUpdateFixture(t);
  const trackedRelative = `${process.platform === "win32" ? "DIST" : "dist"}/hand-maintained.txt`;
  const tracked = put(root, trackedRelative);
  runGit(root, ["add", "--force", "--", trackedRelative]);
  const external = put(data, "external/keep.txt");
  symlinkSync(dirname(external), join(root, ".build-tmp"), "junction");
  const nested = put(root, "test-artifacts/run.log");
  symlinkSync(dirname(external), join(root, "test-artifacts", "linked"), "junction");
  mkdirSync(join(root, "node_modules", ".vite"), { recursive: true });
  linkSync(external, join(root, "node_modules", ".vite", "hard-linked.txt"));
  const later = opts.nowMs + 2 * 60 * 60 * 1000;
  const result = runClean({ ...opts, nowMs: later, postUpdate: true });
  assert.equal(result.count, 0);
  assert.ok([tracked, external, nested].every(existsSync));
  assert.ok(existsSync(join(root, "node_modules", ".vite", "hard-linked.txt")));
});

test("scheduled post-update cleanup catches a version change and retries fresh output", (t) => {
  const { root, data, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  const seen = join(data, "clean-observed-version.txt");
  const started = [];
  opts.onCleanup = (version) => started.push(version);
  const artifact = put(root, "dist/index.html");
  const fresh = put(root, "test-artifacts/latest.log", true);

  writeFileSync(installed, "0.3.77");
  assert.deepEqual(runScheduledPostUpdate(data, opts), { result: null, skipCheckoutOutputs: false });
  assert.equal(readFileSync(seen, "utf8"), "0.3.77\n");
  assert.ok(existsSync(artifact), "establishing the baseline does not clean");
  writeFileSync(installed, "0.3.77");
  assert.deepEqual(runScheduledPostUpdate(data, opts), { result: null, skipCheckoutOutputs: false }, "the same version may rewrite the marker at startup");

  writeFileSync(installed, "0.3.78");
  assert.deepEqual(runScheduledPostUpdate(data, { ...opts, customProcessList: "cargo cargo build" }), { result: null, skipCheckoutOutputs: true });
  assert.equal(runScheduledPostUpdate(data, { ...opts, dryRun: true }).result.count, 1);
  assert.ok(existsSync(artifact));
  assert.equal(runScheduledPostUpdate(data, opts).result.count, 1);
  assert.ok(!existsSync(artifact));
  assert.ok(existsSync(fresh));
  assert.equal(readFileSync(seen, "utf8"), "0.3.77\n");

  const later = { ...opts, nowMs: opts.nowMs + 2 * 60 * 60 * 1000 };
  assert.equal(runScheduledPostUpdate(data, later).result.count, 1);
  assert.ok(!existsSync(fresh));
  assert.equal(readFileSync(seen, "utf8"), "0.3.78\n");
  assert.deepEqual(runScheduledPostUpdate(data, later), { result: null, skipCheckoutOutputs: false });
  assert.deepEqual(started, ["0.3.78", "0.3.78", "0.3.78"]);
});

test("the regular scheduled pass preserves overlapping output during a post-update transition", (t) => {
  const { root, data, scratch, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  writeFileSync(installed, "0.3.77");
  runScheduledPostUpdate(data, opts);
  writeFileSync(installed, "0.3.78");

  const fresh = put(root, "dist/refreshing.html", true);
  const tracked = put(root, "node_modules/.vite/keep.txt");
  runGit(root, ["add", "--force", "--", "node_modules/.vite/keep.txt"]);
  const temporary = ownedTemp(scratch, "consilium-sign-a12345", true);
  const busy = runScheduledPostUpdate(data, { ...opts, customProcessList: "cargo cargo build" });
  const regular = runClean({ ...opts, skipCheckoutOutputs: busy.skipCheckoutOutputs });
  assert.equal(regular.count, 1, "unrelated due maintenance can still run when the build ends");
  assert.ok(!existsSync(temporary));
  assert.ok(existsSync(fresh));
  assert.ok(existsSync(tracked));

  const idle = runScheduledPostUpdate(data, opts);
  assert.equal(idle.result.count, 0);
  const stillDue = runClean({ ...opts, skipCheckoutOutputs: idle.skipCheckoutOutputs });
  assert.equal(stillDue.count, 0);
  assert.ok(existsSync(fresh));
  assert.ok(existsSync(tracked));
});

test("a transient checkout or Git inspection failure leaves the version transition pending", (t) => {
  const { root, data, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  const seen = join(data, "clean-observed-version.txt");
  const artifact = put(root, "dist/index.html");
  writeFileSync(installed, "0.3.77");
  runScheduledPostUpdate(data, opts);
  writeFileSync(installed, "0.3.78");

  const offline = runScheduledPostUpdate(data, {
    ...opts, customRootDir: join(dirname(root), "unavailable-checkout"),
  });
  assert.equal(offline.result.count, 0);
  assert.equal(offline.skipCheckoutOutputs, true);
  assert.equal(readFileSync(seen, "utf8"), "0.3.77\n");

  const git = (cwd, args) => {
    if (args[0] === "ls-files") throw new Error("temporary Git inspection failure");
    return runGit(cwd, args);
  };
  const deferred = runScheduledPostUpdate(data, { ...opts, git });
  assert.equal(deferred.result.count, 0);
  assert.equal(deferred.skipCheckoutOutputs, true);
  assert.equal(readFileSync(seen, "utf8"), "0.3.77\n");
  const regular = runClean({ ...opts, scheduled: true, skipCheckoutOutputs: deferred.skipCheckoutOutputs });
  assert.equal(regular.count, 0);
  assert.ok(existsSync(artifact));

  assert.equal(runScheduledPostUpdate(data, opts).result.count, 1);
  assert.ok(!existsSync(artifact));
  assert.equal(readFileSync(seen, "utf8"), "0.3.78\n");
});

test("normal scheduled cleanup uses the same guards even after a version is recorded", (t) => {
  const { root, data, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  const seen = join(data, "clean-observed-version.txt");
  writeFileSync(installed, "0.3.77");
  runScheduledPostUpdate(data, opts);
  const tracked = put(root, "node_modules/.vite/keep.txt");
  runGit(root, ["add", "--force", "--", "node_modules/.vite/keep.txt"]);
  const external = put(data, "external/keep.txt");
  symlinkSync(dirname(external), join(root, "dist"), "junction");
  writeFileSync(installed, "0.3.78");

  const transition = runScheduledPostUpdate(data, opts);
  assert.equal(transition.result.count, 0);
  assert.equal(readFileSync(seen, "utf8"), "0.3.78\n", "known protected paths do not prolong the transition");
  const regularOpts = { ...opts, scheduled: true };
  assert.equal(runClean(regularOpts).count, 0);
  assert.ok(existsSync(join(root, "dist")));
  assert.ok(existsSync(external));
  assert.ok(existsSync(tracked));

  rmSync(join(root, "dist"), { recursive: true, force: true });
  const fresh = put(root, "dist/new.html", true);
  assert.equal(runClean(regularOpts).count, 0);
  assert.ok(existsSync(fresh));
  const idle = { ...regularOpts, nowMs: opts.nowMs + 2 * 60 * 60 * 1000 };
  const preview = runClean({ ...idle, dryRun: true });
  assert.equal(preview.count, 1);
  assert.ok(existsSync(fresh));
  assert.equal(runClean(idle).count, 1);
  assert.ok(!existsSync(fresh));
  assert.ok(existsSync(tracked));
});

test("transition cleanup still reports its reclaimed output if the stamp write fails", (t) => {
  const { root, data, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  const seen = join(data, "clean-observed-version.txt");
  writeFileSync(installed, "0.3.77");
  runScheduledPostUpdate(data, opts);
  writeFileSync(installed, "0.3.78");
  const artifact = put(root, "dist/index.html");
  const savedStamp = join(data, "saved-observed-version.txt");
  const transition = runScheduledPostUpdate(data, {
    ...opts,
    remove(path, flags) {
      rmSync(path, flags);
      renameSync(seen, savedStamp);
      mkdirSync(seen);
    },
  });
  assert.equal(transition.result.count, 1);
  assert.ok(transition.result.totalBytes > 0);
  assert.ok(!existsSync(artifact));
  rmSync(seen, { recursive: true, force: true });
  renameSync(savedStamp, seen);
  assert.equal(readFileSync(seen, "utf8"), "0.3.77\n");
  assert.equal(runScheduledPostUpdate(data, opts).result.count, 0);
  assert.equal(readFileSync(seen, "utf8"), "0.3.78\n");
});

test("scheduled notifications include transition-only and combined cleanup results", (t) => {
  const { root, data, scratch, opts, put } = postUpdateFixture(t);
  const installed = join(data, "last-version.txt");
  writeFileSync(installed, "0.3.77");
  runScheduledPostUpdate(data, opts);
  writeFileSync(installed, "0.3.78");
  put(root, "dist/index.html");
  ownedTemp(scratch, "consilium-sign-a12345", true);
  const transition = runScheduledPostUpdate(data, opts);
  const regular = runClean({ ...opts, scheduled: true, skipCheckoutOutputs: transition.skipCheckoutOutputs });
  const combined = combineCleanupResults(transition.result, regular);
  assert.equal(combined.count, 2);
  assert.equal(combined.totalBytes, transition.result.totalBytes + regular.totalBytes);
  assert.deepEqual(combined.removed, [...transition.result.removed, ...regular.removed]);
  assert.match(cleanupNote({
    reason: "low-disk", computer: "fixture", result: combined, freeBefore: 1, freeAfter: 2,
  }), /Removed 1 idle generated output\(s\), 1 old snapshot\(s\) and temporary item\(s\)/);

  const transitionOnly = combineCleanupResults(transition.result, null);
  assert.deepEqual(transitionOnly, transition.result);
  assert.match(cleanupNote({
    reason: "post-update", computer: "fixture",
    result: { ...transitionOnly, totalBytes: 128 * 1024 * 1024 }, freeBefore: null, freeAfter: null,
  }), /Ran because Consilium was updated\. Removed 1 idle generated output\(s\) and freed 128\.0 MB\./);
});

function cargoFixture(t) {
  const base = realpathSync.native(mkdtempSync(join(tmpdir(), "clean-builds-")));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  const data = join(base, "data");
  const root = join(base, "repo");
  const jobs = join(base, "jobs");
  const standalone = join(base, "standalone");
  for (const dir of [data, root, jobs, standalone]) mkdirSync(dir);
  const config = join(data, "clean-build-roots.json");
  writeFileSync(config, JSON.stringify({ targets: [standalone], jobRoots: [jobs] }));
  writeFileSync(join(data, "last-version.txt"), "1.2.1");
  const stamp = join(data, "clean-observed-version.txt");
  writeFileSync(stamp, "1.2.0");
  const opts = {
    customRootDir: root, customDataDir: data, customProcessList: "",
    customTmpDirs: [], customWorktrees: [], nowMs: Date.now() + 48 * 3600_000,
  };
  return { data, root, jobs, standalone, stamp, config, opts };
}

function cargoProfile(target, profile = "debug") {
  const path = join(target, profile);
  mkdirSync(join(path, "build"), { recursive: true });
  writeFileSync(join(target, ".rustc_info.json"), '{"rustc_fingerprint":123}');
  writeFileSync(join(path, ".cargo-lock"), "");
  writeFileSync(join(path, "build", "generated.obj"), "generated");
  return path;
}

test("an update reclaims only old Cargo profiles and keeps the job's source backups and logs", t => {
  const { jobs, data, standalone, stamp, opts } = cargoFixture(t);
  const job = join(jobs, "job-one");
  const paths = [cargoProfile(job), cargoProfile(join(job, "target")), cargoProfile(standalone, "release")];
  for (const file of ["test.log", "script.ps1", "original.rs.bak"]) writeFileSync(join(job, file), "keep");
  const preview = runScheduledPostUpdate(data, { ...opts, dryRun: true });
  assert.equal(preview.result.count, 3);
  assert.ok(paths.every(existsSync));
  assert.equal(readFileSync(stamp, "utf8").trim(), "1.2.0");
  assert.equal(runScheduledPostUpdate(data, opts).result.count, 3);
  assert.ok(paths.every(path => !existsSync(path)));
  for (const file of ["test.log", "script.ps1", "original.rs.bak"]) assert.equal(readFileSync(join(job, file), "utf8"), "keep");
  assert.equal(readFileSync(stamp, "utf8").trim(), "1.2.1");
  assert.equal(runScheduledPostUpdate(data, opts).result, null);
});

test("scheduled cleanup protects recent output, mixed folders, installers and malformed metadata", t => {
  const { jobs, opts } = cargoFixture(t);
  const fresh = cargoProfile(join(jobs, "fresh"));
  const now = opts.nowMs / 1000;
  utimesSync(join(fresh, "build", "generated.obj"), now, now);
  writeFileSync(join(cargoProfile(join(jobs, "mixed")), "private.txt"), "keep");
  mkdirSync(join(cargoProfile(join(jobs, "staged"), "release"), "bundle"));
  const invalid = join(jobs, "invalid");
  cargoProfile(invalid);
  writeFileSync(join(invalid, ".rustc_info.json"), "{}");
  const ok = cargoProfile(join(jobs, "safe"));
  const result = runClean({ ...opts, scheduled: true });
  assert.deepEqual(result.removed.map(x => x.path), [ok]);
  assert.ok(existsSync(fresh));
});

test("links inside a build or pointing at an entire job are protected", t => {
  const { root, jobs, opts } = cargoFixture(t);
  const path = cargoProfile(join(jobs, "job"));
  const outside = join(root, "outside");
  cargoProfile(outside);
  const type = process.platform === "win32" ? "junction" : "dir";
  symlinkSync(outside, join(path, "build", "redirect"), type);
  symlinkSync(outside, join(jobs, "redirect"), type);
  assert.equal(runClean({ ...opts, postUpdate: true }).count, 0);
  assert.ok(existsSync(join(outside, "debug")));
});

test("unreadable activity and builds that start during cleanup defer the version stamp", t => {
  const { data, stamp, standalone, opts } = cargoFixture(t);
  const path = cargoProfile(standalone);
  for (const customProcessList of [null, "cargo.exe build", "node --test"]) {
    assert.equal(runScheduledPostUpdate(data, { ...opts, customProcessList }).result, null);
  }
  for (const start of [2, 3]) {
    let probes = 0;
    const customProcessList = () => ++probes === start ? "rustc.exe" : "";
    assert.equal(runScheduledPostUpdate(data, { ...opts, customProcessList }).result.count, 0);
    assert.ok(existsSync(path));
    assert.equal(readFileSync(stamp, "utf8").trim(), "1.2.0");
  }
  assert.equal(runScheduledPostUpdate(data, opts).result.count, 1);
});

test("the checkout must ignore a Cargo profile with no tracked content", t => {
  const { root, opts, config } = cargoFixture(t);
  const path = cargoProfile(join(root, "src-tauri", "target"));
  writeFileSync(config, JSON.stringify({ targets: [join(root, "src-tauri", "target")] }));
  const run = git => runClean({ ...opts, postUpdate: true, git });
  assert.equal(run(() => { throw Object.assign(new Error("not ignored"), { status: 1 }); }).count, 0);
  assert.equal(run((_, args) => args[0] === "ls-files" ? "tracked" : "").count, 0);
  assert.ok(existsSync(path));
  assert.equal(run(() => "").count, 1);
});

test("scheduled worktree cleanup never removes a protected profile via its parent", t => {
  const { root, opts, config } = cargoFixture(t);
  const wt = join(root, "worktree");
  const target = join(wt, "src-tauri", "target");
  const debug = cargoProfile(target);
  const release = cargoProfile(target, "release");
  mkdirSync(join(release, "bundle"));
  writeFileSync(config, JSON.stringify({ targets: [target] }));
  const result = runClean({ ...opts, git: () => "", scheduled: true, worktrees: true,
    customWorktrees: [{ path: wt, state: "dirty", removable: false }] });
  assert.deepEqual(result.removed.map(item => item.path), [debug]);
  assert.ok(existsSync(join(release, "bundle")));
});

test("Cargo sibling hardlinks count once, but a link outside the profile blocks cleanup", t => {
  const { root, opts } = cargoFixture(t);
  const target = join(root, "src-tauri", "target");
  const profile = cargoProfile(target);
  const scan = () => runClean({ ...opts, dryRun: true, postUpdate: true, git: () => "" });
  const file = join(profile, "build", "generated.obj");
  linkSync(file, join(profile, "build", "generated.lib"));
  assert.equal(scan().count, 1);
  const bytes = scan().totalBytes;
  linkSync(file, join(profile, "build", "generated.a"));
  assert.equal(scan().totalBytes, bytes);
  linkSync(file, join(root, "external"));
  assert.equal(scan().count, 0);
});
