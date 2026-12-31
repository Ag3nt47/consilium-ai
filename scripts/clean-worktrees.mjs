// Finds agent worktrees whose work is finished, for scripts/clean.mjs.
//
// Each AI works in its own git worktree (docs/COORDINATION.md). Nothing removed them afterwards,
// so a council that ran for days left a hundred checkouts behind, some with a multi-gigabyte Rust
// build cache, until the disk was nearly full and the whole computer slowed down.
//
// A worktree counts as finished only when removing it can lose nothing:
//   - it is not the main checkout and is not locked,
//   - it has no modified, staged or untracked files,
//   - the only ignored files in it are ones a build makes again,
//   - every commit on it is already on the default branch (merged, rebased or squash-merged),
//   - and nothing was checked out or committed in it for a day.
// Its branch is always kept, so `git worktree add <path> <branch>` brings it back.

import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, readFileSync, realpathSync, statSync } from "node:fs";
import { isAbsolute, join, resolve } from "node:path";

/** A worktree an AI created today may simply not have its first commit yet. */
export const WORKTREE_MIN_IDLE_MS = 24 * 60 * 60 * 1000;

/** Ignored output that a build, a test run or `npm ci` makes again, so it may go with a worktree. */
// Git names the folder above when nothing else is in it, so Tauri's schemas are here both ways.
const REBUILT = ["node_modules", "dist", "src-tauri/target", "src-tauri/gen", "src-tauri/gen/schemas", ".build-tmp", "test-artifacts"];

/**
 * One spelling of a folder, to compare paths from git with paths from the system: links and
 * Windows short names (RUNNER~1) are resolved, and Windows letter case is ignored.
 */
export function samePathKey(path) {
  let real = resolve(path);
  try {
    real = realpathSync.native(real);
  } catch {}
  return process.platform === "win32" ? real.toLowerCase() : real;
}

/** Whether `inner` is `outer` or a folder inside it. */
export function isInside(inner, outer) {
  const [a, b] = [samePathKey(inner), samePathKey(outer)];
  return a === b || a.startsWith(b + "/") || a.startsWith(b + "\\");
}

/** Runs git in `cwd` and returns its output. Never takes locks or prompts, so it is safe beside a working AI. */
export function runGit(cwd, args, { timeout = 60_000 } = {}) {
  return execFileSync("git", ["-C", cwd, ...args], {
    encoding: "utf8",
    timeout,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
    env: { ...process.env, GIT_OPTIONAL_LOCKS: "0", GIT_TERMINAL_PROMPT: "0" },
  });
}

function tryGit(git, cwd, args) {
  try {
    return git(cwd, args).replace(/\s+$/, "");
  } catch {
    return null;
  }
}

/** Every worktree of the repository at `repo`, main checkout first. */
export function listWorktrees(repo, git = runGit) {
  const out = tryGit(git, repo, ["worktree", "list", "--porcelain"]);
  if (out === null) return [];
  const list = [];
  let current = null;
  for (const line of out.split(/\r?\n/)) {
    if (line.startsWith("worktree ")) {
      current = { path: line.slice("worktree ".length), branch: null, locked: false, prunable: false, bare: false, main: list.length === 0 };
      list.push(current);
    } else if (!current) {
      continue;
    } else if (line.startsWith("branch ")) {
      current.branch = line.slice("branch ".length).replace(/^refs\/heads\//, "");
    } else if (line === "locked" || line.startsWith("locked ")) {
      current.locked = true;
    } else if (line === "prunable" || line.startsWith("prunable ")) {
      current.prunable = true;
    } else if (line === "bare") {
      current.bare = true;
    }
  }
  return list;
}

/** The branch finished work lands on: the remote's default branch, as last fetched. */
export function defaultBase(repo, git = runGit) {
  const head = tryGit(git, repo, ["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"]);
  for (const ref of [head, "origin/main", "origin/master", "main", "master"]) {
    if (ref && tryGit(git, repo, ["rev-parse", "-q", "--verify", `${ref}^{commit}`]) !== null) return ref;
  }
  return null;
}

/**
 * What the worktree at `path` holds that Git does not: how many files are changed or untracked,
 * and the ignored ones nothing makes again, such as `.env`. Null when git could not say.
 */
export function uncommittedWork(path, git = runGit) {
  let status;
  try {
    // -z gives each name as it is, without quotes or escapes. Untracked files are asked for by
    // name, because a person's own git settings can hide them.
    status = git(path, ["status", "--porcelain", "-z", "--untracked-files=normal", "--ignored"]);
  } catch {
    return null;
  }
  let changes = 0;
  const ignored = [];
  const entries = status.split("\0");
  for (let i = 0; i < entries.length; i++) {
    const entry = entries[i];
    if (!entry) continue;
    if (entry.startsWith("!! ")) {
      const name = entry.slice(3).replace(/\/$/, "");
      if (!REBUILT.includes(name)) ignored.push(name);
      continue;
    }
    changes++;
    if (/^(?:[RC].|.[RC]) /.test(entry)) i++; // a rename or copy names the old path next
  }
  return { changes, ignored };
}

/**
 * Whether everything in the worktree at `path` is already on `base`.
 * Returns `{ state }`: "finished", "dirty" (uncommitted or untracked files), "ignored" (ignored
 * files that nothing makes again), "unmerged" (commits that are not on `base`) or "unknown" (git
 * could not say, so it is left alone).
 */
export function worktreeState(path, base, git = runGit) {
  const work = uncommittedWork(path, git);
  if (work === null) return { state: "unknown" };
  if (work.changes) return { state: "dirty", changes: work.changes };
  if (work.ignored.length) return { state: "ignored", files: work.ignored };
  const ahead = tryGit(git, path, ["rev-list", "--count", `${base}..HEAD`]);
  if (ahead === null) return { state: "unknown" };
  if (ahead === "0") return { state: "finished" };
  // Rebased or cherry-picked: each commit's change is on the base under another id.
  const cherry = tryGit(git, path, ["cherry", base, "HEAD"]);
  if (cherry !== null && !/^\+/m.test(cherry)) return { state: "finished" };
  // Squash-merged: the branch's whole change is on the base as one commit. Compare against a
  // commit made of the branch's final tree on top of where it left the base. `commit-tree` only
  // writes an unreferenced object; it moves no branch and touches no file.
  const fork = tryGit(git, path, ["merge-base", base, "HEAD"]);
  const squashed = fork && tryGit(git, path, [
    "-c", "user.name=Consilium", "-c", "user.email=consilium@local",
    "commit-tree", "HEAD^{tree}", "-p", fork, "-m", "consilium clean: squash check",
  ]);
  const verdict = squashed && tryGit(git, path, ["cherry", base, squashed]);
  if (verdict && verdict.startsWith("-")) return { state: "finished" };
  return { state: "unmerged", commits: Number(ahead) || 0 };
}

/** When something was last checked out, committed or created in the worktree at `path`. */
export function worktreeLastUsedMs(path, git = runGit) {
  const gitDir = tryGit(git, path, ["rev-parse", "--git-dir"]);
  if (!gitDir) return Date.now();
  const admin = isAbsolute(gitDir) ? gitDir : resolve(path, gitDir);
  let newest = 0;
  // HEAD and its log move on every checkout, commit, reset and rebase; `gitdir` is written when
  // the worktree is created. The index is left out: reading status may rewrite it.
  for (const file of [join(admin, "HEAD"), join(admin, "logs", "HEAD"), join(admin, "gitdir"), path]) {
    try {
      newest = Math.max(newest, statSync(file).mtimeMs);
    } catch {}
  }
  return newest || Date.now();
}

/**
 * When someone last worked in the worktree at `path`, ignoring housekeeping: `git gc` rewrites
 * every worktree's log, and removing a build folder changes the date of the folder above it, so
 * worktreeLastUsedMs can call a month-old worktree recent. This reads the time of the last logged
 * action and the dates of uncommitted files instead. Now, when any of it cannot be read.
 */
export function worktreeLastWorkedMs(path, git = runGit) {
  try {
    const admin = resolve(path, git(path, ["rev-parse", "--git-dir"]).trim());
    let newest = 0;
    for (const file of ["HEAD", "gitdir", "index"]) {
      if (existsSync(join(admin, file))) newest = Math.max(newest, statSync(join(admin, file)).mtimeMs);
    }
    const log = join(admin, "logs", "HEAD");
    if (existsSync(log)) {
      const last = readFileSync(log, "utf8").trimEnd().split("\n").pop();
      const seconds = Number(/> (\d+) [+-]\d{4}(?:\t|$)/.exec(last)?.[1]);
      newest = Math.max(newest, seconds ? seconds * 1000 : statSync(log).mtimeMs);
    }
    const changed = git(path, ["ls-files", "-z", "--modified", "--others", "--exclude-standard"]).split("\0");
    for (const name of changed.filter(Boolean)) {
      const file = join(path, name);
      if (existsSync(file)) newest = Math.max(newest, lstatSync(file).mtimeMs);
    }
    return newest || Date.now();
  } catch {
    return Date.now();
  }
}

/**
 * Every worktree of `repo` with what cleanup may do with it.
 * `removable` is true only for a finished, unlocked, idle worktree outside the main checkout.
 */
export function inspectWorktrees(repo, opts = {}) {
  const { git = runGit, nowMs = Date.now(), minIdleMs = WORKTREE_MIN_IDLE_MS, force = false, cwd = process.cwd() } = opts;
  const worktrees = listWorktrees(repo, git);
  const base = opts.base ?? defaultBase(repo, git);
  return worktrees.map((wt) => {
    const path = resolve(wt.path);
    const info = { ...wt, path, base, state: "unknown", removable: false, reason: "" };
    if (wt.main) return { ...info, state: "main", reason: "the main checkout" };
    if (wt.bare) return { ...info, reason: "a bare repository" };
    if (!existsSync(path)) return { ...info, state: "missing", reason: "its folder is gone" };
    if (!base) return { ...info, reason: "no default branch to compare with" };
    const verdict = worktreeState(path, base, git);
    info.state = verdict.state;
    if (verdict.state === "dirty") return { ...info, reason: `${verdict.changes} uncommitted or untracked file(s)` };
    if (verdict.state === "ignored") return { ...info, reason: ignoredReason(verdict.files) };
    if (verdict.state === "unmerged") return { ...info, reason: `${verdict.commits} commit(s) not on ${base}` };
    if (verdict.state !== "finished") return { ...info, reason: "git could not inspect it" };
    if (wt.locked) return { ...info, reason: "locked" };
    if (isInside(cwd, path)) return { ...info, reason: "in use by this command" };
    const idleMs = nowMs - worktreeLastUsedMs(path, git);
    if (!force && idleMs < minIdleMs) return { ...info, reason: "used in the last day" };
    return { ...info, removable: true, reason: `all work is on ${base}` };
  });
}

const ignoredReason = (files) =>
  `ignored files that would be lost: ${files.slice(0, 3).join(", ")}${files.length > 3 ? ` and ${files.length - 3} more` : ""}`;

/**
 * How long git may take to delete a worktree. Stopping it part-way leaves a folder with files
 * missing, which then counts as uncommitted work and is never removed, so this allows for a big
 * worktree on a slow, busy disk.
 */
export const WORKTREE_REMOVE_TIMEOUT_MS = 15 * 60_000;

/**
 * Removes one finished worktree. Git itself refuses if any file in it is modified or untracked,
 * but deletes ignored ones without a word, so they are looked for once more here.
 */
export function removeWorktree(repo, path, git = runGit) {
  const work = uncommittedWork(path, git);
  if (work === null) throw new Error("git could not inspect it");
  if (work.ignored.length) throw new Error(ignoredReason(work.ignored));
  git(repo, ["worktree", "remove", path], { timeout: WORKTREE_REMOVE_TIMEOUT_MS });
}

/** Forgets worktrees whose folders were already deleted. */
export function pruneWorktrees(repo, git = runGit) {
  return tryGit(git, repo, ["worktree", "prune"]) !== null;
}
