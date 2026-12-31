// Exercise the shipped scripts against a local origin. No GitHub access or user Git config.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const tools = fileURLToPath(new URL("../docs/local-skills/tools/", import.meta.url));
const windows = process.platform === "win32";
const bash = windows
  ? resolve(execFileSync("git", ["--exec-path"], { encoding: "utf8" }).trim(), "../../../bin/bash.exe")
  : "bash";
const shells = [];
if (!windows || existsSync(bash)) shells.push([bash, [join(tools, "repo-status.sh")], "--fetch"]);
if (windows) shells.push(["powershell.exe", ["-NoProfile", "-NonInteractive", "-File", join(tools, "repo-status.ps1")], "-Fetch"]);

for (const [shell, args, flag] of shells) {
  test(`repo-status ${flag} refreshes only the two comparisons (${shell})`, t => {
    const dir = mkdtempSync(join(tmpdir(), "consilium-git-status-"));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    const origin = join(dir, "source");
    const local = join(dir, "working copy");
    const env = {
      ...process.env, GIT_CONFIG_GLOBAL: join(dir, "empty"), GIT_CONFIG_NOSYSTEM: "1",
      GIT_AUTHOR_NAME: "Test", GIT_COMMITTER_NAME: "Test",
      GIT_AUTHOR_EMAIL: "git@example.com", GIT_COMMITTER_EMAIL: "git@example.com",
      GIT_ALLOW_PROTOCOL: "file",
    };
    // A caller such as a Git hook can export pointers into the real checkout.
    for (const key of ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES"]) {
      delete env[key];
    }
    const run = (cwd, cmd, ...params) => execFileSync(cmd, params, {
      cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"],
    }).trim();
    const git = (...params) => run(local, "git", ...params);
    const source = (...params) => run(origin, "git", ...params);
    const report = (...opts) => run(local, shell, ...args, ...opts);
    run(dir, "git", "init", "-q", "-b", "trunk", origin);
    source("commit", "--allow-empty", "-qm", "initial");
    source("branch", "topic/pr");
    source("branch", "unrelated");
    run(dir, "git", "clone", "-q", origin, local);
    git("switch", "-qc", "review", "--track", "origin/topic/pr");
    const start = git("rev-parse", "HEAD");
    writeFileSync(join(local, ".git", "FETCH_HEAD"), "previous handoff\n");
    for (const branch of ["trunk", "topic/pr", "unrelated"]) {
      source("switch", "-q", branch);
      source("commit", "--allow-empty", "-qm", branch);
    }
    source("tag", "unrequested", "trunk");
    assert.match(report(), /0 to pull/);
    assert.equal(git("rev-parse", "origin/trunk"), start);
    const text = report(flag);
    assert.match(text, /Compared with origin\/topic\/pr: 0 commit\(s\) not pushed, 1 to pull/);
    assert.match(text, /Compared with origin\/trunk: .*1 new there/);
    assert.equal(git("rev-parse", "origin/unrelated"), start);
    assert.equal(git("tag", "--list"), "");
    assert.equal(git("rev-parse", "HEAD"), start);
    assert.equal(readFileSync(join(local, ".git", "FETCH_HEAD"), "utf8"), "previous handoff\n");
    assert.equal(git("status", "--porcelain"), "");

    git("switch", "-q", "--detach");
    source("switch", "-q", "trunk");
    source("commit", "--allow-empty", "-qm", "new default tip");
    const detached = report(flag);
    assert.match(detached, /detached at/);
    assert.match(detached, /Compared with origin\/trunk: .*2 new there/);
    assert.doesNotMatch(detached, /First push|No upstream/);
    assert.equal(git("rev-parse", "origin/unrelated"), start);

    // A detached checkout with no known default must not fall back to an unrestricted fetch.
    git("remote", "set-head", "origin", "--delete");
    assert.match(report(flag), /No known origin branches/);
    assert.equal(git("rev-parse", "origin/unrelated"), start);

    git("switch", "-q", "review");
    git("remote", "set-url", "origin", join(dir, "offline"));
    assert.match(report(flag), /Comparisons may be stale/);
    assert.equal(readFileSync(join(local, ".git", "FETCH_HEAD"), "utf8"), "previous handoff\n");
  });
}
