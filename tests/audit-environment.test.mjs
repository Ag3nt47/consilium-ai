import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";

function project(t) {
  const root = mkdtempSync(join(tmpdir(), "audit-environment-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const script = join(root, "scripts", "audit-environment.mjs");
  mkdirSync(dirname(script));
  copyFileSync(new URL("../scripts/audit-environment.mjs", import.meta.url), script);
  const write = (file, value) => {
    const path = join(root, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, Buffer.isBuffer(value) ? value : JSON.stringify(value));
  };
  const audit = (env = { ...process.env, PATH: root }) => execFileSync(process.execPath, [script], {
    cwd: root, encoding: "utf8", timeout: 10_000,
    env: { ...env, OLLAMA_MODELS: join(root, "models") },
  });
  return { root, write, audit };
}

test("the audit compares the same dependency section and reports installed versions separately", t => {
  const { write, audit } = project(t);
  write("package.json", { dependencies: { moved: "^1" }, devDependencies: { "@tools/check": "^2" } });
  write("package-lock.json", { packages: {
    "": { devDependencies: { moved: "^1", "@tools/check": "^2" } },
    "node_modules/moved": { version: "1.2.3" },
    "node_modules/@tools/check": { version: "2.1.0" },
  } });
  write("node_modules/moved/package.json", { version: "1.2.3" });
  write("node_modules/@tools/check/package.json", { version: "2.0.0" });
  const output = audit();
  assert.match(output, /Dependency moved: .*lockfile mismatch/);
  assert.match(output, /Dependency @tools\/check: installed 2\.0\.0, lockfile 2\.1\.0/);
});

test("a shared package must match both direct dependency sections", t => {
  const { write, audit } = project(t);
  const manifest = { dependencies: { shared: "^1" }, devDependencies: { shared: "1.2.x" } };
  write("package.json", manifest);
  write("node_modules/shared/package.json", { version: "1.2.3" });
  for (const [root, expected] of [
    [{ ...manifest, dependencies: { shared: "^2" } }, ", lockfile mismatch"],
    [{ devDependencies: manifest.devDependencies }, ", lockfile mismatch"],
    [{ ...manifest, devDependencies: { shared: "1.3.x" } }, ", lockfile mismatch"],
    [manifest, ""],
  ]) {
    write("package-lock.json", { packages: {
      "": root, "node_modules/shared": { version: "1.2.3" },
    } });
    const rows = audit().split(/\r?\n/).filter(line => line.startsWith("Dependency "));
    assert.deepEqual(rows, ["Dependency shared: installed 1.2.3" + expected]);
  }
});

test("missing lockfiles leave the local inventory visible without claiming a mismatch", t => {
  const { write, audit } = project(t);
  write("package.json", { dependencies: { sample: "^1", absent: "1" } });
  write("node_modules/sample/package.json", { version: "1.1.1-rc.1+build" });
  const output = audit();
  assert.match(output, /Dependency sample: installed 1\.1\.1-rc\.1\+build/);
  assert.match(output, /Dependency absent: missing locally/);
  assert.match(output, /No supported npm lockfile/);
  assert.doesNotMatch(output, /lockfile mismatch/);
});

test("malformed UTF-8 cannot turn into matching dependency metadata", t => {
  const { write, audit } = project(t);
  const dependencies = { sample: "file:./\uFFFD" };
  const lock = { packages: { "": { dependencies }, "node_modules/sample": { version: "1.2.3" } } };
  const local = { version: "1.2.3", description: "café" };
  write("package.json", { dependencies });
  write("node_modules/sample/package.json", local);
  // A lone 0xff used to decode as the valid replacement character in the request.
  const corrupt = value => Buffer.from(JSON.stringify(value).replace(/[\uFFFDé]/, "\xff"), "latin1");
  write("package-lock.json", corrupt(lock));
  const unreadable = audit();
  assert.match(unreadable, /No supported npm lockfile was readable/);
  assert.match(unreadable, /^Dependency sample: installed 1\.2\.3$/m);

  write("package-lock.json", lock);
  const valid = audit();
  assert.match(valid, /^Dependency sample: installed 1\.2\.3$/m);
  assert.doesNotMatch(valid, /No supported npm lockfile/);

  write("node_modules/sample/package.json", corrupt(local));
  assert.match(audit(), /Dependency sample: installed version unavailable, lockfile 1\.2\.3/);
  write("package.json", corrupt({ dependencies }));
  assert.match(audit(), /no readable npm package manifest/);
});

test("invalid installed and locked versions cannot appear to agree", t => {
  const { write, audit } = project(t);
  const cases = JSON.parse(readFileSync(new URL("fixtures/environment-versions.json", import.meta.url), "utf8"));
  cases.oversized = ["1.2.3+" + "x".repeat(160), null];
  const dependencies = {};
  const packages = { "": { dependencies } };
  for (const [name, [version]] of Object.entries(cases)) {
    dependencies[name] = "*";
    packages["node_modules/" + name] = { version };
    write("node_modules/" + name + "/package.json", { version });
  }
  write("package.json", { dependencies });
  write("package-lock.json", { packages });
  const lines = audit().split(/\r?\n/).filter(line => line.startsWith("Dependency "));
  const expectedLines = Object.entries(cases).map(([name, [, expected]]) => {
    const status = expected ? "installed " + expected : "installed version unavailable, lockfile mismatch";
    return "Dependency " + name + ": " + status;
  });
  assert.deepEqual(lines.sort(), expectedLines.sort());
});

test("one unreadable version leaves the other side visible", t => {
  const { write, audit } = project(t);
  const dependencies = { badLocal: "^2", badLock: "^2" };
  write("package.json", { dependencies });
  write("package-lock.json", { packages: {
    "": { dependencies },
    "node_modules/badLocal": { version: "2.0.0" },
    "node_modules/badLock": { version: "2..0" },
  } });
  write("node_modules/badLocal/package.json", { version: "2.0.0+" });
  write("node_modules/badLock/package.json", { version: "2.0.0" });
  const output = audit();
  assert.match(output, /^Dependency badLocal: installed version unavailable, lockfile 2\.0\.0$/m);
  assert.match(output, /^Dependency badLock: installed 2\.0\.0, lockfile mismatch$/m);
});

test("an array in the lockfile cannot stand in for a dependency map", t => {
  const { write, audit } = project(t);
  write("package.json", { dependencies: { "0": "^1" } });
  write("package-lock.json", { packages: {
    "": { dependencies: ["^1"] },
    "node_modules/0": { version: "1.0.0" },
  } });
  write("node_modules/0/package.json", { version: "1.0.0" });
  assert.match(audit(), /Dependency 0: installed 1\.0\.0, lockfile mismatch/);
});

test("invalid names, requests and version text cannot add lines to the report", t => {
  const { write, audit } = project(t);
  const dependencies = { "../escape": "1", "@tools/..": "1", "wrong\\path": "1", "bad\nline": "1", numeric: 2, safe: "^1" };
  write("package.json", { dependencies });
  write("package-lock.json", { packages: { "": { dependencies }, "node_modules/safe": { version: "1.2.3" } } });
  write("node_modules/safe/package.json", { version: "2.0.0\nforged output" });
  const output = audit();
  assert.equal(output.match(/^Dependency /gm)?.length, 1);
  assert.match(output, /Dependency safe: .*unavailable/);
  assert.doesNotMatch(output, /escape|wrong|bad|numeric|forged|@tools/);
});

test("the audit bounds package reads and reports incomplete dependency coverage", t => {
  const { write, audit } = project(t);
  const dependencies = Object.fromEntries(Array.from({ length: 129 }, (_, i) => [`pkg-${i}`, "1"]));
  write("package.json", { dependencies });
  write("package-lock.json", { packages: {} });
  const output = audit();
  assert.equal(output.match(/^Dependency /gm)?.length, 128);
  assert.match(output, /audit limit/);
  write("package.json", { dependencies: { omitted: "1" }, padding: "x".repeat(2 * 1024 * 1024) });
  const oversized = audit();
  assert.doesNotMatch(oversized, /^Dependency /m);
  assert.match(oversized, /manifest.*unreadable|readable npm package manifest/i);
  assert.match(oversized, /Ollama inventory/);
});

test("the CLI reads tracked Git status without invoking a configured fsmonitor hook", t => {
  const { root, audit } = project(t);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^GIT_/i.test(key)));
  const home = join(root, "home");
  mkdirSync(home);
  Object.assign(env, {
    HOME: home, USERPROFILE: home, XDG_CONFIG_HOME: home,
    GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(home, "gitconfig"),
    GIT_TERMINAL_PROMPT: "0",
  });
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", timeout: 10_000 });
  git("init", "--template=", "--initial-branch=audit-fixture");
  const tracked = join(root, "tracked.txt");
  writeFileSync(tracked, "original\n");
  git("add", "tracked.txt");
  git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.com", "commit", "-m", "fixture");
  writeFileSync(tracked, "changed content\n");

  const hook = join(root, ".git", "fixture-monitor");
  const marker = join(root, ".git", "fsmonitor-observed");
  writeFileSync(hook, "#!/bin/sh\nprintf 'invoked\\n' >> .git/fsmonitor-observed\nexit 1\n");
  chmodSync(hook, 0o755);
  git("config", "core.fsmonitor", ".git/fixture-monitor");
  git("config", "core.fsmonitorHookVersion", "2");

  // Positive control: optional locks alone do not prevent Git from running this hook.
  git("--no-optional-locks", "status", "--porcelain=v1", "--branch", "--untracked-files=no");
  assert.match(readFileSync(marker, "utf8"), /^invoked$/m);
  rmSync(marker);
  const index = join(root, ".git", "index");
  const config = join(root, ".git", "config");
  const originalIndex = readFileSync(index);
  const originalConfig = readFileSync(config);

  const output = audit(env);
  assert.match(output, /^Repository: audit-fixture \(1 tracked changes\)$/m);
  assert.equal(existsSync(marker), false, "read-only audit ran the repository's fsmonitor hook");
  assert.deepEqual(readFileSync(tracked), Buffer.from("changed content\n"));
  writeFileSync(tracked, "original\n");
  assert.match(audit(env), /^Repository: audit-fixture \(0 tracked changes\)$/m);
  assert.equal(existsSync(marker), false);
  assert.deepEqual(readFileSync(index), originalIndex);
  assert.deepEqual(readFileSync(config), originalConfig);
});

test("the audit ignores an inherited Git checkout and alternate index", t => {
  const { root, audit } = project(t);
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^GIT_/i.test(key)));
  Object.assign(env, {
    GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(root, "empty-config"), LC_ALL: "C",
  });
  const git = (cwd, settings, ...args) => execFileSync("git", args, {
    cwd, env: settings, encoding: "utf8", timeout: 10_000,
  });
  const foreign = join(root, "foreign");
  mkdirSync(foreign);
  git(root, env, "init", "--template=", "--initial-branch=selected");
  git(foreign, env, "init", "--template=", "--initial-branch=elsewhere");
  writeFileSync(join(root, "tracked.txt"), "staged\n");
  git(root, env, "add", "tracked.txt");
  const index = join(root, ".git", "index");
  const original = readFileSync(index);
  const alternate = join(foreign, ".git", "index");
  const redirected = { ...env, GIT_DIR: join(foreign, ".git"), GIT_WORK_TREE: foreign };
  const reindexed = { ...env, GIT_INDEX_FILE: alternate };
  const status = ["--no-optional-locks", "status", "--porcelain=v1", "--branch", "--untracked-files=no"];
  // Positive controls prove that neither inherited environment sees the staged file.
  assert.match(git(root, redirected, ...status), /^## .*elsewhere\r?\n$/);
  assert.match(git(root, reindexed, ...status), /^## .*selected\r?\n$/);
  for (const settings of [env, redirected, reindexed]) {
    assert.match(audit(settings), /^Repository: .*selected \(1 tracked changes\)$/m);
  }
  assert.deepEqual(readFileSync(index), original);
  assert.equal(existsSync(alternate), false);
});
