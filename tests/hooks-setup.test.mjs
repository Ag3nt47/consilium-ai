import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const tools = fileURLToPath(new URL("../docs/local-skills/tools/", import.meta.url));
const file = "pager.test.js";
const active = 'test("pager", verify);\n';
const skipped = active.replace("test", "test.skip");

function project(t) {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-hook-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  // A parent pre-commit hook can export its own index and object directory.
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^GIT_/i.test(name)));
  env.GIT_CONFIG_NOSYSTEM = "1";
  env.GIT_CONFIG_GLOBAL = join(cwd, ".git", "empty-config");
  function run(command, args, code = 0) {
    const result = spawnSync(command, args, { cwd, env, encoding: "utf8", timeout: 15_000 });
    assert.ifError(result.error);
    const output = result.stdout + result.stderr;
    assert.equal(result.status, code, output);
    return output;
  }
  const git = (...args) => run("git", args);
  const write = (text, name = file) => writeFileSync(join(cwd, name), text);
  git("init", "-q");
  git("config", "user.name", "Test");
  git("config", "user.email", "test@example.com");
  run("bash", [join(tools, "hooks-setup.sh")]);
  return { git, run, write };
}

test("the hook rejects a staged skip even after the working copy is fixed", (t) => {
  const { git, run, write } = project(t);
  write(active);
  git("add", file);
  git("commit", "-qm", "Start");
  write(skipped);
  git("add", file);
  write(active);
  const output = run("git", ["commit", "-qm", "Try the staged change"], 1);
  assert.match(output, /pager\.test\.js:1: skips a test/);
  assert.match(output, /Commit stopped: fix what cheat-check lists above/);
  assert.equal(git("show", "HEAD:" + file), active);
  assert.equal(git("show", ":" + file), skipped);
});

test("a clean commit ignores unstaged and untracked skips that a normal check still lists", (t) => {
  const { git, run, write } = project(t);
  write(active);
  git("add", file);
  git("commit", "-qm", "Start");
  const staged = active.replace("pager", "next");
  write(staged);
  git("add", file);
  write(skipped);
  write(skipped, "draft.js");
  const report = run("bash", [join(tools, "cheat-check.sh")], 1);
  assert.match(report, /pager\.test\.js:1: skips a test/);
  assert.match(report, /draft\.js:1: skips a test/);
  git("commit", "-qm", "Only the staged version");
  assert.equal(git("show", "HEAD:" + file), staged);
});

test("the hook checks the index before the first commit exists", (t) => {
  const { git, run, write } = project(t);
  write(skipped);
  git("add", file);
  assert.match(run("git", ["commit", "-qm", "Start"], 1), /pager\.test\.js:1: skips a test/);
  write(active);
  git("add", file);
  git("commit", "-qm", "Start clean");
});

test("a path-only commit uses Git's temporary index and preserves other staged files", (t) => {
  const { git, run, write } = project(t);
  write(active);
  git("add", file);
  git("commit", "-qm", "Start");
  write(skipped, "later.js");
  git("add", "later.js");
  write(active.replace("pager", "next"));
  git("commit", "-qm", "Just the pager", "--only", "--", file);
  assert.equal(git("show", ":later.js"), skipped);
  assert.match(run("git", ["commit", "-qm", "Try the rest"], 1), /later\.js:1: skips a test/);
});

test("an unreadable index cannot produce a clean verdict", (t) => {
  const { run, write } = project(t);
  write("incomplete", ".git/index");
  const output = run("bash", [join(tools, "cheat-check.sh"), "--staged"], 2);
  assert.match(output, /cheat-check could not read the changes/);
  assert.doesNotMatch(output, /RESULT: CLEAN/);
});

test("both installers write the same Git shell checks", () => {
  const source = (ext) => readFileSync(join(tools, "hooks-setup." + ext), "utf8").replaceAll("\r\n", "\n");
  const shell = source("sh").split("<<'HOOK'\n")[1].split("\nHOOK\n")[0];
  const windows = source("ps1").split("$body = @'\n")[1].split("\n'@\n")[0];
  assert.equal(windows, shell);
});
