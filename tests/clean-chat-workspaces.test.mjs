import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { cleanupNote, findCleanableTargets, runClean } from "../scripts/clean.mjs";

const DAY = 86_400_000;
const id = "11111111-1111-4111-8111-aaaaaaaaaaaa";
const other = "22222222-2222-4222-8222-bbbbbbbbbbbb";
const key = "fedcba98-7654-4321-8765-abcdef012345:0000000000000001";
const boardData = (records, tombstones = {}) => ({ version: 1, id: "network-task-board-v1", records, tombstones });
const write = (path, data) => writeFileSync(path, JSON.stringify(data));
const linkType = process.platform === "win32" ? "junction" : "dir";

function fixture(t, createWork = true) {
  const base = realpathSync.native(mkdtempSync(join(tmpdir(), "idle-chat-test-")));
  t.after(() => rmSync(base, { recursive: true, force: true, maxRetries: 5 }));
  const data = join(base, "data");
  const home = join(data, "chat-workspaces", id);
  const work = join(home, "work");
  const chats = join(data, "conversations");
  const owner = join(home, "owner.json");
  const used = join(home, "last-used");
  const marker = join(home, "cleanup-eligible.json");
  const lock = join(home, "cleaning");
  const board = join(chats, "network.tasks.json");
  const tasks = join(home, "tasks.json");
  const meta = join(chats, id + ".json");
  const journal = join(chats, id + ".jsonl");
  const old = Date.now();
  const now = old + 9 * DAY;
  mkdirSync(createWork ? work : home, { recursive: true });
  mkdirSync(chats);
  write(owner, { version: 1, conversation: id });
  writeFileSync(used, String(old));
  write(meta, { id, updated: old, workspace: null });
  writeFileSync(journal, JSON.stringify({ ts: old, text: "preserve the conversation" }) + "\n");
  const opts = { customRootDir: join(base, "repo"), customDataDir: data, customTmpDirs: [], customWorktrees: [],
    customProcessList: "consilium.exe", nowMs: now, data: true };
  const run = (extra = {}) => runClean({ ...opts, ...extra });
  const later = (extra = {}) => run({ nowMs: now + DAY + 10, ...extra });
  const assign = (status = "done", updated = old) => {
    write(tasks, { version: 1, conversation: id, keys: [key] });
    write(board, boardData({ [key]: { key, task: { status, updated } } }));
  };
  return { base, data, home, work, chats, owner, used, marker, lock, board, tasks, meta, journal, old, now, opts, run, later, assign };
}

function git(cwd, ...args) {
  return execFileSync("git", ["-c", "user.name=Fixture", "-c", "user.email=fixture@localhost", "-c", "commit.gpgsign=false", ...args],
    { cwd, windowsHide: true, stdio: "pipe", env: { ...process.env, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1", GIT_TERMINAL_PROMPT: "0" } });
}

function clone(f, dest = f.work) {
  const origin = join(f.base, "origin");
  mkdirSync(origin);
  git(origin, "init", "-q", "-b", "main");
  writeFileSync(join(origin, "tracked.txt"), "published");
  writeFileSync(join(origin, ".gitignore"), "ignored.txt\n");
  git(origin, "add", ".");
  git(origin, "commit", "-qm", "fixture");
  git(f.base, "clone", "-q", "--no-local", origin, dest);
  return dest;
}

function cache(f) {
  const target = join(f.work, "target");
  const profile = join(target, "debug");
  mkdirSync(join(profile, "build"), { recursive: true });
  write(join(target, ".rustc_info.json"), { rustc_fingerprint: 42 });
  writeFileSync(join(profile, ".cargo-lock"), "");
  writeFileSync(join(profile, "build", "object.o"), "generated");
  return target;
}

test("dry-run is inert, ordinary data cleanup removes only empty idle work and keeps the chat", t => {
  const f = fixture(t);
  f.assign();
  const saved = [f.board, f.tasks, f.used, f.owner, f.journal, f.meta].map(p => [p, readFileSync(p)]);
  assert.equal(f.run({ data: false }).count, 0);
  assert.equal(f.run({ dryRun: true }).count, 1);
  assert.ok(existsSync(f.work) && !existsSync(f.lock) && !existsSync(f.marker));
  const result = f.run({ longRun: true, scheduled: true });
  assert.equal(result.count, 1);
  assert.ok(!existsSync(f.work) && !existsSync(f.lock));
  assert.match(cleanupNote({ reason: "interval", computer: "fixture", result, freeBefore: 1, freeAfter: 1 }), /idle chat workspace/);
  for (const [p, bytes] of saved) assert.deepEqual(readFileSync(p), bytes);
  assert.equal(f.run().count, 0);
});

test("a deleted chat can give up its empty work without deleting the ownership sidecars", t => {
  const f = fixture(t);
  rmSync(f.meta);
  rmSync(f.journal);
  assert.equal(f.run().count, 1);
  assert.ok(existsSync(f.owner) && existsSync(f.used));
});

test("force never overrides recent activity, a pending session, the cleaning gate or a busy process", t => {
  const f = fixture(t);
  for (const customProcessList of [null, "cargo.exe build", "node --test", "rustc"]) {
    assert.equal(f.run({ customProcessList, force: true }).count, 0);
  }
  writeFileSync(f.lock, "another cleaner");
  assert.equal(f.run({ force: true }).count, 0);
  assert.equal(readFileSync(f.lock, "utf8"), "another cleaner");
  rmSync(f.lock);
  write(join(f.data, "turns.json"), { [id]: { turn: "still pending" } });
  assert.equal(f.run().count, 0);
  write(join(f.data, "turns.json"), { [other]: { turn: "unrelated" } });
  writeFileSync(f.used, String(f.now));
  assert.equal(f.run({ force: true }).count, 0);
  writeFileSync(f.used, String(f.old));
  utimesSync(f.used, f.now / 1000, f.now / 1000);
  assert.equal(f.run().count, 0);
  writeFileSync(f.used, String(f.old));
  write(f.journal, { ts: f.now });
  assert.equal(f.run().count, 0);
  write(f.journal, { ts: f.old });
  write(f.meta, { id, updated: f.now });
  assert.equal(f.run().count, 0);
  write(f.meta, { id, updated: f.old });
  assert.equal(f.run().count, 1);
});

test("every mapped stable record must exist and have been done for a full week", t => {
  const f = fixture(t);
  for (const status of ["todo", "doing", "blocked"]) {
    f.assign(status);
    assert.equal(f.run({ force: true }).count, 0);
  }
  f.assign("done", f.now);
  assert.equal(f.run().count, 0);
  f.assign();
  write(f.tasks, { version: 1, conversation: id, keys: [key, "offline:0000000000000002"] });
  assert.equal(f.run().count, 0);
  write(f.tasks, { version: 1, conversation: id, keys: [] });
  assert.equal(f.run().count, 0);
  f.assign();
  write(f.board, boardData({ [key]: { key: "other:0000000000000002", task: { status: "done", updated: f.old } } }));
  assert.equal(f.run().count, 0);
  writeFileSync(f.board, "{");
  assert.equal(f.run().count, 0);
  assert.ok(existsSync(f.work));
});

test("the cleaner rejects malformed and duplicate replica keys even if the board maps them to Done", t => {
  const f = fixture(t);
  const evidence = keys => {
    write(f.tasks, { version: 1, conversation: id, keys });
    write(f.board, boardData(Object.fromEntries(keys.map(k => [k, { key: k, task: { status: "done", updated: f.old } }]))));
  };
  for (const keys of [[key, key], ...[
    1, "", "1", ":0000000000000001", "foo:bar:0000000000000001", "bad.id:0000000000000001",
    "é:0000000000000001", "r:1", "r:00000000000000000", "r:000000000000000g", "r:0000000000000001\n",
    "r:0000000000000000", "r:ffffffffffffffff", "r:FfFfFfFfFfFfFfFf", "a".repeat(97) + ":0000000000000001",
  ].map(k => [k])]) {
    evidence(keys);
    assert.equal(f.run({ dryRun: true }).count, 0, JSON.stringify(keys));
  }
  evidence(["a".repeat(96) + ":FFFFFFFFFFFFFFFE", "Upper_01-:000000000000000A"]);
  assert.equal(f.run({ dryRun: true }).count, 1);
});

test("lost task proof or a pruned record invalidates the marker and keeps the cache", t => {
  const f = fixture(t);
  cache(f);
  f.assign();
  f.run();
  assert.ok(existsSync(f.marker));
  rmSync(f.tasks);
  assert.equal(f.later().count, 0);
  assert.ok(!existsSync(f.marker) && existsSync(f.work));
  f.assign();
  f.run();
  assert.ok(existsSync(f.marker));
  write(f.board, boardData({}, { [key]: { key } }));
  assert.equal(f.later().count, 0);
  assert.ok(!existsSync(f.marker) && existsSync(f.work));
});

test("an explicit chat or default at the automatic folder protects it, unrelated external paths never get cleaned", t => {
  const f = fixture(t);
  const external = join(f.base, "external");
  mkdirSync(external);
  writeFileSync(join(external, "keep.txt"), "original");
  write(f.meta, { id, updated: f.old, workspace: f.work });
  assert.equal(f.run().count, 0);
  write(f.meta, { id, updated: f.old, workspace: external });
  write(join(f.chats, other + ".json"), { id: other, updated: f.old, workspace: join(f.work, "nested") });
  assert.equal(f.run().count, 0);
  rmSync(join(f.chats, other + ".json"));
  write(join(f.data, "council.json"), { default_workspace: f.work });
  assert.equal(f.run().count, 0);
  write(join(f.data, "council.json"), { default_workspace: external });
  assert.equal(f.run().count, 1);
  assert.equal(readFileSync(join(external, "keep.txt"), "utf8"), "original");
});

test("a mismatched owner, noncanonical ID, or link at any level blocks cleanup", t => {
  const f = fixture(t);
  write(f.owner, { version: 1, conversation: other });
  assert.equal(f.run().count, 0);
  const renamed = join(f.data, "chat-workspaces", "arbitrary-folder");
  mkdirSync(join(renamed, "work"), { recursive: true });
  write(join(renamed, "owner.json"), { version: 1, conversation: "arbitrary-folder" });
  writeFileSync(join(renamed, "last-used"), String(f.old));
  assert.equal(f.run().count, 0);
  assert.ok(existsSync(join(renamed, "work")));
  write(f.owner, { version: 1, conversation: id });
  const outside = join(f.base, "outside");
  mkdirSync(outside);
  const linked = fixture(t, false);
  symlinkSync(outside, linked.work, linkType);
  assert.equal(linked.run().count, 0);
  assert.ok(existsSync(outside));
  symlinkSync(outside, join(f.work, "child"), linkType);
  assert.equal(f.run().count, 0);
  const alias = join(f.base, "alias");
  mkdirSync(alias);
  symlinkSync(join(f.data, "chat-workspaces"), join(alias, "chat-workspaces"), linkType);
  assert.equal(f.run({ customDataDir: alias }).count, 0);
  assert.ok(existsSync(outside) && existsSync(f.work));
});

test("a private clean Git checkout needs two observations and remains recoverable from its origin", t => {
  const f = fixture(t);
  clone(f);
  assert.equal(f.run({ dryRun: true }).count, 0);
  assert.ok(!existsSync(f.marker));
  assert.equal(f.run().count, 0);
  assert.ok(existsSync(f.marker));
  assert.equal(f.run({ nowMs: f.now + DAY - 1 }).count, 0);
  assert.equal(f.later({ dryRun: true }).count, 1);
  assert.ok(existsSync(f.work));
  assert.equal(f.later().count, 1);
  assert.ok(!existsSync(f.work) && !existsSync(f.marker) && !existsSync(f.lock));
  assert.equal(readFileSync(join(f.base, "origin", "tracked.txt"), "utf8"), "published");
});

test("changes, ignored files, stashes, unpublished branches and unpushed commits never qualify", t => {
  const f = fixture(t);
  f.assign();
  const repo = clone(f, join(f.work, "project"));
  const keep = () => {
    assert.equal(f.run().count, 0);
    assert.ok(!existsSync(f.marker) && existsSync(repo));
  };
  for (const name of ["ignored.txt", "private.zip", ".gitmodules"]) {
    writeFileSync(join(repo, name), "keep");
    keep();
    rmSync(join(repo, name));
  }
  writeFileSync(join(repo, "tracked.txt"), "unsaved");
  keep();
  git(repo, "stash", "push", "-q");
  keep();
  git(repo, "stash", "pop", "-q");
  git(repo, "commit", "-qam", "unpublished");
  keep();
  git(repo, "branch", "local-only");
  git(repo, "checkout", "-q", "--detach", "origin/main");
  keep();
});

test("new activity invalidates an earlier marker and a late file is retained under the lock", t => {
  const f = fixture(t);
  f.assign();
  clone(f, join(f.work, "project"));
  f.run();
  assert.ok(existsSync(f.marker));
  rmSync(f.tasks);
  assert.equal(f.later().count, 0, "losing recorded task proof cannot convert this clone into an unassigned one");
  assert.ok(existsSync(f.work));
  f.assign();
  writeFileSync(f.used, String(f.now));
  assert.equal(f.later().count, 0);
  assert.ok(!existsSync(f.marker));
  const nowMs = f.now + 9 * DAY;
  f.run({ nowMs });
  assert.ok(existsSync(f.marker));
  let probes = 0;
  const customProcessList = () => {
    if (++probes === 2) {
      assert.ok(existsSync(f.lock));
      writeFileSync(join(f.work, "deliverable.zip"), "late");
    }
    return "";
  };
  assert.equal(f.run({ nowMs: nowMs + 2 * DAY, customProcessList }).count, 0);
  assert.equal(readFileSync(join(f.work, "deliverable.zip"), "utf8"), "late");
  assert.ok(!existsSync(f.marker) && !existsSync(f.lock));
});

test("a cache needs task completion and generic cleanup cannot bypass the chat gate", t => {
  const f = fixture(t);
  const target = cache(f);
  write(join(f.data, "clean-build-roots.json"), { targets: [target] });
  const opts = { ...f.opts, scheduled: true, worktrees: true, force: true,
    customWorktrees: [{ path: f.work, state: "finished", removable: true }], turnActive: false };
  assert.deepEqual(findCleanableTargets(opts), []);
  assert.deepEqual(findCleanableTargets({ ...opts, postUpdate: true }), []);
  assert.equal(f.run().count, 0);
  assert.ok(!existsSync(f.marker));
  f.assign();
  const archive = join(target, "debug", "build", "deliverable.zip");
  writeFileSync(archive, "archive");
  f.run();
  assert.ok(!existsSync(f.marker));
  rmSync(archive);
  writeFileSync(join(f.work, "release.zip"), "do not discard");
  f.run();
  assert.ok(!existsSync(f.marker));
  rmSync(join(f.work, "release.zip"));
  f.run();
  assert.ok(existsSync(f.marker));
  assert.equal(f.later().count, 1);
  assert.ok(!existsSync(f.work) && existsSync(f.board));
});
