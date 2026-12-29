// Tests for the long-run cleanup in scripts/clean.mjs: finished worktrees, idle build caches,
// app-data upkeep and the health report. Real git repositories in temporary folders.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { cleanupDue, cleanupNote, findCleanableTargets, healthReport, markCleaned, newestConversation, postNote, runClean } from "../scripts/clean.mjs";
import { inspectWorktrees, isInside, listWorktrees, removeWorktree, runGit, samePathKey, worktreeState } from "../scripts/clean-worktrees.mjs";

const DAY = 24 * 60 * 60 * 1000;
// Every git here, the cleanup's own included, ignores the machine's git settings: a fixed
// identity, no line-ending conversion and no signing, the same on macOS, Windows and Linux.
const settings = join(mkdtempSync(join(tmpdir(), "consilium-test-gitconfig-")), "config");
writeFileSync(settings, "[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n");
Object.assign(process.env, {
  GIT_AUTHOR_NAME: "Test",
  GIT_AUTHOR_EMAIL: "test@localhost",
  GIT_COMMITTER_NAME: "Test",
  GIT_COMMITTER_EMAIL: "test@localhost",
  GIT_CONFIG_GLOBAL: settings,
  GIT_CONFIG_NOSYSTEM: "1",
});
process.on("exit", () => rmSync(join(settings, ".."), { recursive: true, force: true }));

function git(cwd, ...args) {
  return execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
}

/** Git and the system may spell one folder differently (links, Windows short names and case). */
const key = samePathKey;
const at = (list, path) => list.find((wt) => key(wt.path) === key(path));

function commit(cwd, file, text, message) {
  writeFileSync(join(cwd, file), text);
  git(cwd, "add", file);
  git(cwd, "commit", "-q", "-m", message);
}

/** A repository on `main` with one commit, in its own temporary folder. */
function fixture() {
  const home = realpathSync.native(mkdtempSync(join(tmpdir(), "consilium-test-worktrees-")));
  const repo = join(home, "app");
  mkdirSync(repo);
  git(repo, "init", "-q", "-b", "main");
  writeFileSync(join(repo, ".gitignore"), "node_modules/\ndist/\n.build-tmp/\n/test-artifacts/\nsrc-tauri/target/\nsrc-tauri/gen/schemas/\n.env\n*.gguf\n");
  git(repo, "add", ".gitignore");
  git(repo, "commit", "-q", "-m", "start");
  const worktree = (name, branch = `ai/test/${name}`) => {
    const path = join(home, `app-${name}`);
    git(repo, "worktree", "add", "-q", path, "-b", branch);
    return path;
  };
  return { home, repo, worktree, done: () => rmSync(home, { recursive: true, force: true }) };
}

const clean = (f, extra = {}) => ({
  customTmpDirs: [join(f.home, "no-tmp")],
  customDataDir: join(f.home, "no-data"),
  customRootDir: f.repo,
  customProcessList: "",
  buildActive: false,
  turnActive: false,
  worktrees: true,
  nowMs: Date.now() + 2 * DAY,
  ...extra,
});

function quiet(run) {
  const { log, warn } = console;
  console.log = console.warn = () => {};
  try {
    return run();
  } finally {
    console.log = log;
    console.warn = warn;
  }
}

test("lists every worktree with the main checkout first", () => {
  const f = fixture();
  try {
    const path = f.worktree("one");
    const list = listWorktrees(f.repo);
    assert.equal(list.length, 2);
    assert.equal(key(list[0].path), key(f.repo));
    assert.equal(list[0].main, true);
    assert.equal(key(list[1].path), key(path));
    assert.equal(list[1].branch, "ai/test/one");
    assert.equal(list[1].main, false);
  } finally {
    f.done();
  }
});

test("a worktree is finished only when all of its work is on the default branch", () => {
  const f = fixture();
  try {
    const merged = f.worktree("merged");
    commit(merged, "merged.txt", "done\n", "merged work");
    git(f.repo, "merge", "-q", "--no-ff", "-m", "merge", "ai/test/merged");

    const squashed = f.worktree("squashed");
    commit(squashed, "a.txt", "one\n", "first half");
    commit(squashed, "b.txt", "two\n", "second half");
    git(f.repo, "merge", "-q", "--squash", "ai/test/squashed");
    git(f.repo, "commit", "-q", "-m", "squashed work (#1)");

    const picked = f.worktree("picked");
    commit(picked, "picked.txt", "picked\n", "picked work");
    git(f.repo, "cherry-pick", "ai/test/picked");

    const unmerged = f.worktree("unmerged");
    commit(unmerged, "wip.txt", "not landed\n", "work in progress");

    const untracked = f.worktree("untracked");
    writeFileSync(join(untracked, "notes.txt"), "an AI's notes\n");

    const edited = f.worktree("edited");
    writeFileSync(join(edited, ".gitignore"), "changed\n");

    const fresh = f.worktree("fresh");

    assert.equal(worktreeState(merged, "main").state, "finished", "merged with a merge commit");
    assert.equal(worktreeState(squashed, "main").state, "finished", "squash-merged");
    assert.equal(worktreeState(picked, "main").state, "finished", "cherry-picked");
    assert.equal(worktreeState(fresh, "main").state, "finished", "nothing committed");
    assert.deepEqual(worktreeState(unmerged, "main"), { state: "unmerged", commits: 1 });
    assert.equal(worktreeState(untracked, "main").state, "dirty");
    assert.equal(worktreeState(edited, "main").state, "dirty");
  } finally {
    f.done();
  }
});

test("a worktree used in the last day stays, even when it has nothing to lose", () => {
  const f = fixture();
  try {
    const path = f.worktree("just-created");
    const now = at(inspectWorktrees(f.repo), path);
    assert.equal(now.state, "finished");
    assert.equal(now.removable, false, "an AI may be about to start work in it");
    assert.match(now.reason, /last day/);

    const later = at(inspectWorktrees(f.repo, { nowMs: Date.now() + 2 * DAY }), path);
    assert.equal(later.removable, true);
  } finally {
    f.done();
  }
});

test("the main checkout, locked worktrees and the folder the command runs in are never removable", () => {
  const f = fixture();
  try {
    const locked = f.worktree("locked");
    git(f.repo, "worktree", "lock", locked);
    const here = f.worktree("here");
    const inspected = inspectWorktrees(f.repo, { nowMs: Date.now() + 2 * DAY, cwd: join(here, "src") });
    const of = (path) => at(inspected, path);
    assert.equal(of(f.repo).state, "main");
    assert.equal(of(f.repo).removable, false);
    assert.equal(of(locked).removable, false);
    assert.equal(of(here).removable, false);
  } finally {
    f.done();
  }
});

test("cleanup removes finished worktrees, keeps their branches, and leaves unfinished work alone", () => {
  const f = fixture();
  try {
    const finished = f.worktree("finished");
    commit(finished, "done.txt", "done\n", "finished work");
    git(f.repo, "merge", "-q", "--no-ff", "-m", "merge", "ai/test/finished");
    mkdirSync(join(finished, "node_modules", "pkg"), { recursive: true });
    writeFileSync(join(finished, "node_modules", "pkg", "index.js"), "module.exports = 1;\n");

    const unmerged = f.worktree("unmerged");
    commit(unmerged, "wip.txt", "not landed\n", "work in progress");
    const dirty = f.worktree("dirty");
    writeFileSync(join(dirty, "notes.txt"), "keep me\n");

    const preview = quiet(() => runClean(clean(f, { dryRun: true })));
    assert.deepEqual(preview.targets.map((t) => key(t.path)), [key(finished)]);
    assert.ok(existsSync(finished), "a dry run removes nothing");

    const result = quiet(() => runClean(clean(f)));
    assert.equal(result.count, 1);
    assert.ok(!existsSync(finished), "the finished worktree is gone");
    assert.equal(git(f.repo, "rev-parse", "--verify", "ai/test/finished"), git(f.repo, "rev-parse", "main^2"), "its branch is kept");
    assert.ok(existsSync(join(unmerged, "wip.txt")), "commits that are not on main stay");
    assert.ok(existsSync(join(dirty, "notes.txt")), "untracked files stay");
    assert.ok(existsSync(join(f.repo, ".gitignore")), "the main checkout stays");
    assert.equal(listWorktrees(f.repo).length, 3);
  } finally {
    f.done();
  }
});

/** Puts a small file at `path` in a worktree, making its folders. */
function put(root, path, text = "x\n") {
  mkdirSync(join(root, path, ".."), { recursive: true });
  writeFileSync(join(root, path), text);
}

test("an ignored file that nothing makes again keeps its worktree, and the reason is printed", () => {
  const f = fixture();
  try {
    const built = f.worktree("built");
    mkdirSync(join(built, "src-tauri"));
    commit(built, "src-tauri/Cargo.toml", "x\n", "work"); // as in this repository, so git names what is ignored inside it
    git(f.repo, "merge", "-q", "--no-ff", "-m", "merge", "ai/test/built");
    for (const output of ["node_modules/a/i.js", "dist/index.html", "src-tauri/gen/schemas/acl.json", ".build-tmp/x", "test-artifacts/shot.png"]) put(built, output);

    const secret = f.worktree("secret");
    put(secret, ".env", "KEY=1\n");
    put(secret, "node_modules/a/i.js");
    const model = f.worktree("model");
    put(model, "models/own weights é.gguf");
    const nested = f.worktree("nested");
    put(nested, "tools/node_modules/a/i.js");

    const lines = [];
    const { log, warn } = console;
    console.log = (line) => lines.push(line);
    console.warn = (line) => lines.push(line);
    let result;
    try {
      result = runClean(clean(f, { force: true }));
    } finally {
      console.log = log;
      console.warn = warn;
    }
    assert.equal(result.count, 1);
    assert.ok(!existsSync(built), "build output may go with its worktree");
    assert.ok(existsSync(join(secret, ".env")));
    assert.ok(existsSync(join(model, "models/own weights é.gguf")));
    assert.ok(existsSync(join(nested, "tools/node_modules/a/i.js")), "only the known folders count as output");
    const kept = lines.filter((line) => line.startsWith("Kept: "));
    assert.equal(kept.length, 3, lines.join("\n"));
    assert.ok(kept.some((line) => /ignored files that would be lost: \.env\)$/.test(line)), kept.join("\n"));

    // Running it again changes nothing and says the same.
    assert.equal(quiet(() => runClean(clean(f, { force: true }))).count, 0);
    assert.ok(existsSync(join(secret, ".env")));
  } finally {
    f.done();
  }
});

test("a .env written after the inspection still stops the removal", () => {
  const f = fixture();
  try {
    const path = f.worktree("late");
    assert.equal(worktreeState(path, "main").state, "finished");
    put(path, ".env", "KEY=1\n");
    assert.throws(() => removeWorktree(f.repo, path), /would be lost: \.env/);
    assert.ok(existsSync(join(path, ".env")));
  } finally {
    f.done();
  }
});

test("git gets far longer to delete a worktree than to inspect one", () => {
  const f = fixture();
  try {
    const path = f.worktree("slow");
    const calls = [];
    removeWorktree(f.repo, path, (cwd, args, options) => {
      calls.push({ args, options });
      return runGit(cwd, args, options);
    });
    const removal = calls.find(({ args }) => args[0] === "worktree" && args[1] === "remove");
    // Stopped part-way, a removal leaves missing files that count as uncommitted work for good.
    assert.ok(removal.options.timeout >= 10 * 60_000);
    assert.ok(calls.filter((call) => call !== removal).every(({ options }) => options === undefined));
    assert.ok(!existsSync(path));
  } finally {
    f.done();
  }
});

test("a git setting that hides untracked files does not make a worktree look finished", () => {
  const f = fixture();
  try {
    git(f.repo, "config", "status.showUntrackedFiles", "no");
    const path = f.worktree("hidden");
    put(path, "notes.txt");
    assert.deepEqual(worktreeState(path, "main"), { state: "dirty", changes: 1 });
  } finally {
    f.done();
  }
});

test("worktrees are left alone unless asked for", () => {
  const f = fixture();
  try {
    f.worktree("finished");
    const targets = findCleanableTargets(clean(f, { worktrees: false }));
    assert.deepEqual(targets, []);
  } finally {
    f.done();
  }
});

test("finished worktrees survive active turns, builds and failed process inspection, even with force", () => {
  const f = fixture();
  try {
    const finished = f.worktree("finished");
    const options = [
      { buildActive: true },
      { turnActive: true },
      { customProcessList: null, buildActive: undefined, turnActive: undefined },
    ];
    for (const active of options) {
      const result = quiet(() => runClean(clean(f, { force: true, ...active })));
      assert.equal(result.count, 0);
      assert.ok(existsSync(finished), "an active or uninspectable process may still use the checkout");
      assert.equal(listWorktrees(f.repo).length, 2);
    }
    const idle = quiet(() => runClean(clean(f)));
    assert.equal(idle.count, 1, "the finished checkout can be removed when agents and builds stop");
    assert.ok(!existsSync(finished));
  } finally {
    f.done();
  }
});

test("an unfinished worktree keeps its source but gives up a day-old build cache", () => {
  const f = fixture();
  try {
    const active = f.worktree("active");
    commit(active, "wip.txt", "not landed\n", "work in progress");
    const cache = join(active, "src-tauri", "target");
    mkdirSync(join(cache, "debug"), { recursive: true });
    writeFileSync(join(cache, "debug", "app.o"), "x".repeat(4096));

    const now = Date.now();
    assert.deepEqual(findCleanableTargets(clean(f, { nowMs: now })), [], "a cache built today may be in use");

    const targets = findCleanableTargets(clean(f, { nowMs: now + 2 * DAY }));
    assert.deepEqual(targets.map((t) => [key(t.path), t.category]), [[key(cache), "idle worktree build cache"]]);
    assert.deepEqual(findCleanableTargets(clean(f, { nowMs: now + 2 * DAY, buildActive: true })), [], "never during a build");

    quiet(() => runClean(clean(f, { nowMs: now + 2 * DAY })));
    assert.ok(!existsSync(cache));
    assert.ok(existsSync(join(active, "wip.txt")));
  } finally {
    f.done();
  }
});

test("app-data upkeep keeps recent safety snapshots and never touches conversations", () => {
  const home = realpathSync.native(mkdtempSync(join(tmpdir(), "consilium-test-data-")));
  try {
    const data = join(home, "data");
    const now = Date.now();
    const old = (path, ageMs) => utimesSync(path, (now - ageMs) / 1000, (now - ageMs) / 1000);
    mkdirSync(join(data, "conversations"), { recursive: true });
    for (const [i, age] of [30 * DAY, 20 * DAY, 10 * DAY, 9 * DAY, 2 * DAY, DAY].entries()) {
      const dir = join(data, "safety", `session-${1000 + i}`);
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, "ledger.json"), "{}");
      old(join(dir, "ledger.json"), age);
      old(dir, age);
    }
    const log = join(data, "conversations", "c1.jsonl");
    writeFileSync(log, '{"seq":1}\n');
    const staleSave = join(data, "turns.json.53377-be1791c9.tmp");
    writeFileSync(staleSave, "{}");
    old(staleSave, 2 * DAY);
    const staleMeta = join(data, "conversations", "c1.json.53394-c0394d23.tmp");
    writeFileSync(staleMeta, "{}");
    old(staleMeta, 2 * DAY);
    const liveSave = join(data, "turns.json.777-abcdef01.tmp");
    writeFileSync(liveSave, "{}");

    const base = { customTmpDirs: [join(home, "no-tmp")], customDataDir: data, customRootDir: join(home, "no-root"), buildActive: false, turnActive: false, nowMs: now };
    assert.deepEqual(findCleanableTargets(base), [], "nothing in app data is cleaned unless asked for");

    const names = findCleanableTargets({ ...base, data: true }).map((t) => t.path.slice(data.length + 1).replace(/\\/g, "/")).sort();
    assert.deepEqual(names, [
      "conversations/c1.json.53394-c0394d23.tmp",
      "safety/session-1000",
      "safety/session-1001",
      "safety/session-1002",
      "turns.json.53377-be1791c9.tmp",
    ]);
    assert.ok(existsSync(log));
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("the health report names what slows a long-running council down", () => {
  const f = fixture();
  try {
    const data = join(f.home, "data");
    mkdirSync(join(data, "conversations"), { recursive: true });
    const line = `${JSON.stringify({ seq: 1, text: "x".repeat(1000) })}\n`;
    writeFileSync(join(data, "conversations", "long.jsonl"), line.repeat(6000));
    writeFileSync(join(data, "conversations", "short.jsonl"), line);
    for (let i = 0; i < 10; i++) f.worktree(`done-${i}`);

    const opts = { customRootDir: f.repo, customDataDir: data, nowMs: Date.now() + 2 * DAY };
    const low = healthReport({ ...opts, statfs: () => ({ bavail: 1_000_000, blocks: 30_000_000, bsize: 4096 }) });
    assert.ok(low.lines.some((l) => /^Disk: /.test(l)));
    assert.ok(low.lines.some((l) => /^Conversations: 2,/.test(l)));
    assert.ok(low.lines.some((l) => /^Worktrees: 10 \(10 finished and removable/.test(l)), low.lines.join("\n"));
    assert.ok(low.warnings.some((w) => /disk space is free/.test(w)));
    assert.ok(low.warnings.some((w) => /Conversation long is .* \(6000 entries\)/.test(w)), low.warnings.join("\n"));
    assert.ok(low.warnings.some((w) => /10 finished worktrees/.test(w)));
    assert.ok(!low.warnings.some((w) => /Conversation short/.test(w)));

    const roomy = healthReport({ ...opts, customDataDir: join(f.home, "empty"), customWorktrees: [], statfs: () => ({ bavail: 30_000_000, blocks: 60_000_000, bsize: 4096 }) });
    assert.deepEqual(roomy.warnings, []);
  } finally {
    f.done();
  }
});

test("folders are compared the way the system sees them", () => {
  const f = fixture();
  try {
    const inner = join(f.repo, "src");
    mkdirSync(inner);
    assert.ok(isInside(inner, f.repo));
    assert.ok(isInside(f.repo, f.repo));
    assert.ok(!isInside(f.repo, inner));
    assert.ok(!isInside(`${f.repo}-other`, f.repo), "a sibling whose name starts the same is outside");
  } finally {
    f.done();
  }
});

test("a scheduled cleanup is due on its first check, every N days, and sooner on a nearly full disk", () => {
  const data = mkdtempSync(join(tmpdir(), "consilium-test-due-"));
  try {
    const now = Date.now();
    const GB = 1024 ** 3;
    assert.equal(cleanupDue(join(data, "missing"), 2, now), "first", "it never ran");
    markCleaned(data, now);
    assert.equal(cleanupDue(data, 2, now + DAY), null, "checked the next day");
    assert.equal(cleanupDue(data, 2, now + 2 * DAY - 60_000), "interval", "two days later, at the same time of day");
    assert.equal(cleanupDue(data, 2, now + 5 * DAY), "interval", "the computer was off for days");
    assert.equal(cleanupDue(data, 1, now + DAY), "interval");
    assert.equal(cleanupDue(data, 2, now - DAY), "first", "the clock was set back: not a recent run");

    assert.equal(cleanupDue(data, 2, now + DAY, 5 * GB), "low-disk", "a nearly full disk brings it forward");
    assert.equal(cleanupDue(data, 2, now + DAY, 50 * GB), null, "a disk with room does not");
    assert.equal(cleanupDue(data, 2, now + 60 * 60 * 1000, 5 * GB), null, "but not again an hour after a cleanup that could not free enough");
    assert.equal(cleanupDue(data, 2, now + 4 * 60 * 60 * 1000, 6 * GB), null, "low, not critical: half a day");
    assert.equal(cleanupDue(data, 2, now + 4 * 60 * 60 * 1000, 4 * GB), "low-disk", "almost full: again after three hours");
    assert.equal(cleanupDue(data, 2, now + 2 * 60 * 60 * 1000, 4 * GB), null, "but not sooner");

    writeFileSync(join(data, "clean-last-run.txt"), "not a time");
    assert.equal(cleanupDue(data, 2, now), "first");
  } finally {
    rmSync(data, { recursive: true, force: true });
  }
});

test("the chat notice says what was done and is silent about a run that did not matter", () => {
  const GB = 1024 ** 3;
  const worktree = { path: "/w/a", category: "finished worktree", bytes: GB, worktreeOf: "/repo" };
  const cache = { path: "/w/b/src-tauri/target", category: "idle worktree build cache", bytes: 3 * GB };
  const temp = { path: "/tmp/stage.log", category: "temporary artifact", bytes: 10 };

  const big = cleanupNote({
    reason: "low-disk",
    computer: "Test-Mac",
    result: { count: 3, totalBytes: 4 * GB + 10, removed: [worktree, cache, temp] },
    freeBefore: 5 * GB,
    freeAfter: 9 * GB,
    warnings: ["Conversation abc is 14.8 MB (7599 entries). Start a new one with `New conversation`."],
  });
  assert.match(big, /^\[Consilium cleanup on Test-Mac \| automatic\] Ran because free disk space was down to 5\.00 GB\./);
  assert.match(big, /Removed 1 finished worktree\(s\), branches kept, 1 idle build cache\(s\), 1 old snapshot\(s\) and temporary item\(s\) and freed 4\.00 GB\./);
  assert.match(big, /9\.00 GB is free now\./);
  assert.match(big, /Conversations and task boards were not touched/);
  assert.match(big, /Still needs attention: Conversation abc is 14\.8 MB/);
  assert.ok(!big.includes("\n") && !big.includes("`"), "one paragraph with nothing a chat would run");
  assert.doesNotMatch(big, /^\s*(TASK|REQUEST):/im);

  const small = { count: 1, totalBytes: 10, removed: [temp] };
  assert.equal(cleanupNote({ reason: "interval", computer: "c", result: small, freeBefore: 50 * GB, freeAfter: 50 * GB }), null);
  assert.match(cleanupNote({ reason: "interval", computer: "c", result: { count: 1, totalBytes: GB, removed: [worktree] }, freeBefore: null, freeAfter: null }), /the scheduled upkeep was due/);
  assert.match(cleanupNote({ reason: "low-disk", computer: "c", result: { count: 0, totalBytes: 0, removed: [] }, freeBefore: GB, freeAfter: GB }), /Nothing could be removed safely\./);
});

test("the notice goes to the conversation used last, through the consilium command", () => {
  const data = mkdtempSync(join(tmpdir(), "consilium-test-note-"));
  try {
    assert.equal(newestConversation(data), null);
    assert.equal(postNote(data, "hello"), "there is no conversation to post in");

    const dir = join(data, "conversations");
    mkdirSync(dir);
    const older = "11111111-1111-4111-8111-111111111111";
    const newer = "22222222-2222-4222-8222-222222222222";
    writeFileSync(join(dir, `${older}.json`), JSON.stringify({ id: older, updated: 100 }));
    writeFileSync(join(dir, `${newer}.json`), JSON.stringify({ id: newer, updated: 200 }));
    writeFileSync(join(dir, "auto-run.json"), JSON.stringify({ updated: 999 }));
    writeFileSync(join(dir, `${older}.tasks.json`), "{}");
    assert.equal(newestConversation(data), newer);

    const calls = [];
    const missing = Object.assign(new Error("not found"), { code: "ENOENT" });
    const exec = (command, args) => {
      calls.push([command, ...args]);
      if (command === "first") throw missing;
    };
    assert.equal(postNote(data, "hello", { commands: ["first", "second"], exec }), null);
    assert.deepEqual(calls, [["first", "say", "-c", newer, "hello"], ["second", "say", "-c", newer, "hello"]]);
    assert.equal(postNote(data, "hello", { commands: ["first"], exec }), "the consilium command was not found");
  } finally {
    rmSync(data, { recursive: true, force: true });
  }
});

test("Windows cleanup uses the installed exe without a shell or a working PATH shim", () => {
  const env = { LOCALAPPDATA: "C:\\Users\\Test User\\AppData\\Local", ProgramFiles: "C:\\Program Files" };
  const conversation = "11111111-1111-4111-8111-111111111111";
  const text = 'Space is low & "quoted" | 5% <free> (check)';
  const calls = [];
  const exec = (command, args, options) => {
    calls.push(command);
    assert.deepEqual(args, ["say", "-c", conversation, text]);
    assert.ok(!options.shell);
    assert.equal(options.windowsHide, true);
    assert.equal(options.timeout, 60_000);
  };
  assert.equal(postNote("", text, { platform: "win32", env, conversation, exec }), null);
  assert.deepEqual(calls, ["C:\\Users\\Test User\\AppData\\Local\\Consilium\\consilium.exe"]);
});

test("cleanup falls back only when the executable is missing", () => {
  const env = { LOCALAPPDATA: "D:\\Apps", ProgramFiles: "C:\\Program Files" };
  const calls = [];
  const opts = {
    platform: "win32", env, conversation: "fixture",
    exec(command) {
      calls.push(command);
      if (command !== "consilium") throw Object.assign(new Error("missing"), { code: "ENOENT" });
    },
  };
  assert.equal(postNote("", "hello", opts), null);
  assert.deepEqual(calls, [
    "D:\\Apps\\Consilium\\consilium.exe",
    "D:\\Apps\\Programs\\Consilium\\consilium.exe",
    "C:\\Program Files\\Consilium\\consilium.exe",
    "consilium",
  ]);
  calls.length = 0;
  assert.equal(postNote("", "hello", { ...opts, env: { LOCALAPPDATA: "relative" } }), null);
  assert.deepEqual(calls, ["consilium"]);

  calls.length = 0;
  const error = postNote("", "hello", {
    ...opts, exec(command) {
      calls.push(command);
      throw Object.assign(new Error("timed out"), { code: "ETIMEDOUT", stderr: Buffer.alloc(0) });
    },
  });
  assert.equal(error, "ETIMEDOUT");
  assert.deepEqual(calls, ["D:\\Apps\\Consilium\\consilium.exe"]);
});
