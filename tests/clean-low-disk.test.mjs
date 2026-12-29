// On a low disk, scripts/clean.mjs may take node_modules from idle worktrees, and only from those.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { cleanupNote, runClean } from "../scripts/clean.mjs";
import { runGit, worktreeLastWorkedMs } from "../scripts/clean-worktrees.mjs";

const DAY = 24 * 60 * 60 * 1000;
const deps = (path) => join(path, "node_modules");

function fixture(t, names) {
  const top = realpathSync.native(mkdtempSync(join(tmpdir(), "low-disk-")));
  t.after(() => rmSync(top, { recursive: true, force: true }));
  const repo = join(top, "repo");
  mkdirSync(repo);
  const git = (...args) => runGit(repo, ["-c", "user.name=t", "-c", "user.email=t@local", ...args]);
  git("init", "-q");
  // No trailing slash, so a node_modules that is a link is ignored too.
  writeFileSync(join(repo, ".gitignore"), "node_modules\n");
  writeFileSync(join(repo, "package-lock.json"), "{}\n");
  git("add", ".");
  git("commit", "-qm", "start");
  const trees = {};
  for (const name of names) {
    trees[name] = join(top, name);
    git("worktree", "add", "-q", "-b", name, trees[name]);
    writeFileSync(join(trees[name], "notes.txt"), "uncommitted work");
    mkdirSync(join(deps(trees[name]), "pkg"), { recursive: true });
    writeFileSync(join(deps(trees[name]), "pkg", "index.js"), "x".repeat(1000));
  }
  mkdirSync(join(top, "data"));
  mkdirSync(join(top, "tmp"));
  const clean = (extra = {}) => runClean({
    worktrees: true, lowDisk: true, scheduled: true, nowMs: Date.now() + 5 * DAY,
    customRootDir: repo, customDataDir: join(top, "data"), customTmpDirs: [join(top, "tmp")],
    customProcessList: "", ...extra,
  });
  return { top, repo, trees, git, clean };
}

test("a low disk takes idle dependencies and keeps the work beside them", (t) => {
  const { trees, repo, clean } = fixture(t, ["idle"]);
  mkdirSync(deps(repo));
  const result = clean();
  assert.equal(result.count, 1);
  assert.ok(!existsSync(deps(trees.idle)));
  assert.ok(existsSync(join(trees.idle, "notes.txt")));
  assert.ok(existsSync(deps(repo)), "the main checkout keeps its own");
  assert.match(cleanupNote({ reason: "low-disk", computer: "c", result, freeBefore: 1, freeAfter: 2 }), /1 idle worktree dependency folder\(s\)/);
});

test("dependencies stay with room on the disk, in recent worktrees, on a dry run and during a build", (t) => {
  const { trees, clean } = fixture(t, ["idle"]);
  for (const extra of [{ lowDisk: false }, { nowMs: Date.now() + 2 * DAY }, { dryRun: true }, { customProcessList: "cargo cargo test" }, { customProcessList: () => null }]) {
    clean(extra);
    assert.ok(existsSync(deps(trees.idle)), JSON.stringify(extra));
  }
});

test("a finished worktree loses only its dependencies while an AI is working", (t) => {
  const { trees, clean } = fixture(t, ["done"]);
  rmSync(join(trees.done, "notes.txt"));
  clean({ customProcessList: "claude claude" });
  assert.ok(!existsSync(deps(trees.done)));
  assert.ok(existsSync(join(trees.done, "package-lock.json")));
});

test("dependencies another checkout links to, or a program runs from, stay", (t) => {
  const { top, trees, clean } = fixture(t, ["shared", "linked", "running", "idle"]);
  rmSync(deps(trees.linked), { recursive: true });
  symlinkSync(deps(trees.shared), deps(trees.linked), "junction");
  mkdirSync(join(top, "other-repo"));
  symlinkSync(deps(trees.running), deps(join(top, "other-repo")), "junction");
  clean();
  assert.ok(existsSync(join(deps(trees.shared), "pkg", "index.js")));
  assert.ok(existsSync(join(deps(trees.linked), "pkg", "index.js")));
  assert.ok(existsSync(deps(trees.running)), "a checkout of another repository links to it");
  assert.ok(!existsSync(deps(trees.idle)));

  rmSync(join(top, "other-repo"), { recursive: true });
  clean({ customProcessList: `node ${deps(trees.running)}/serve.js` });
  assert.ok(existsSync(deps(trees.running)));
});

test("locked worktrees and tracked dependencies stay", (t) => {
  const { trees, git, clean } = fixture(t, ["locked", "tracked"]);
  git("worktree", "lock", trees.locked);
  runGit(trees.tracked, ["add", "-f", "node_modules/pkg/index.js"]);
  clean();
  assert.ok(existsSync(deps(trees.locked)));
  assert.ok(existsSync(deps(trees.tracked)));
});

test("housekeeping does not make an old worktree look used, but an edit does", (t) => {
  const { repo, trees } = fixture(t, ["old"]);
  const admin = join(repo, ".git", "worktrees", "old");
  const log = join(admin, "logs", "HEAD");
  const then = Math.floor(Date.now() / 1000) - 10 * 24 * 60 * 60;
  writeFileSync(log, readFileSync(log, "utf8").replace(/> \d+ /g, `> ${then} `));
  for (const file of [join(admin, "HEAD"), join(admin, "gitdir"), join(admin, "index"), join(trees.old, "notes.txt")]) utimesSync(file, then, then);
  // The log was just rewritten and the folder just changed, as after `git gc` and a removed build.
  assert.equal(worktreeLastWorkedMs(trees.old), then * 1000);
  writeFileSync(join(trees.old, "notes.txt"), "an edit today");
  assert.ok(Date.now() - worktreeLastWorkedMs(trees.old) < DAY);
  assert.ok(Date.now() - worktreeLastWorkedMs(join(repo, "missing")) < DAY, "unreadable counts as in use");
});

test("a repeated low-disk run speaks up only when it freed something", () => {
  const note = { reason: "low-disk", computer: "c", freeBefore: 1, freeAfter: 1, result: { count: 0, totalBytes: 0, removed: [] } };
  assert.match(cleanupNote(note), /Nothing could be removed safely/);
  assert.equal(cleanupNote({ ...note, repeat: true }), null);
});
