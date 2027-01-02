import assert from "node:assert/strict";
import { cpSync, existsSync, linkSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import test from "node:test";
import { checkInstalled, runFixture, runReadyProcess } from "../scripts/check-installed-skills.mjs";

const windows = process.platform === "win32";

// The source fixture exercises the checker on any development machine. The acceptance
// command itself cannot read this tree and must receive a real app executable.
function seed({ env, data }) {
  const chats = join(data, "conversations");
  mkdirSync(chats);
  writeFileSync(join(chats, "fixture.json"), JSON.stringify({ title: "Offline acceptance fixture" }));
  const folder = env.CONSILIUM_SKILLS_DIR;
  // The repository's index and its README are not runbooks emitted by the app.
  cpSync(new URL("../docs/local-skills/", import.meta.url), folder, {
    recursive: true,
    filter: (file) => !["README.md", "index.json"].includes(basename(file)),
  });
  cpSync(new URL("../docs/known-issues.md", import.meta.url), join(folder, "consilium-known-issues.md"));
  const tools = join(folder, "tools");
  for (const file of readdirSync(folder).filter((name) => name.endsWith(".md"))) {
    const path = join(folder, file);
    const contents = readFileSync(path, "utf8")
      .replaceAll("{shell}", windows ? "powershell" : "bash")
      .replaceAll("{tools}", tools)
      .replace(/\{tool:([\w-]+)\}/g, (_, name) =>
        windows ? `& "${join(tools, name)}.ps1"` : `bash "${join(tools, name)}.sh"`);
    writeFileSync(path, contents);
  }
  return folder;
}

test("the installed check requires a specific absolute executable path", async () => {
  for (const binary of [undefined, "", "consilium", "./consilium"]) {
    await assert.rejects(() => checkInstalled(binary), /absolute path/);
  }
});

test("each emitted tool runs in a fresh fixture and reports simulated dependencies separately", async () => {
  let root;
  const result = await runFixture((fixture) => {
    const { env, data, bin } = fixture;
    root = dirname(data);
    assert.equal(env.HOME, join(root, "home"));
    assert.equal(env.CONSILIUM_DATA, data);
    assert.equal(env.CONSILIUM_SKILLS_DIR, join(data, "skills"));
    assert.equal(env.GIT_ALLOW_PROTOCOL, "none");
    assert.equal(env.GIT_CONFIG_NOSYSTEM, "1");
    assert.equal(env.PATH.split(windows ? ";" : ":")[0], bin);
    for (const key of ["NODE_OPTIONS", "BASH_ENV", "GIT_DIR", "GIT_WORK_TREE", "SSH_AUTH_SOCK", "GH_TOKEN", "HTTPS_PROXY"]) {
      assert.ok(!Object.hasOwn(env, key));
    }
    assert.deepEqual(JSON.parse(readFileSync(join(data, "council.json"))), { auto_install_updates: false, members: [] });
    seed(fixture);
  });
  assert.equal(result.runbooks, 16);
  assert.equal(result.shell, windows ? "PowerShell" : "Bash");
  assert.deepEqual(result.direct, ["repo-status", "project-check", "tool-check", "edit-file", "cheat-check", "docs-search", "hooks-setup"]);
  assert.deepEqual(Object.keys(result.simulatedDependencies), ["ci-status", "page-check", "sandbox-run"]);
  assert.equal(existsSync(root), false);
});

test("missing, linked or incorrectly rendered files fail before any tool starts and clean up", async () => {
  for (const [change, reason] of [
    [(folder) => rmSync(join(folder, "tools", "edit-file.ps1")), /edit-file\.ps1/],
    [(folder) => linkSync(join(folder, "tools", "edit-file.sh"), join(folder, "alias")), /unlinked regular file/],
    [(folder) => writeFileSync(join(folder, "kit-toolbox.md"), "bash /some/other/tools.sh"), /Runbook points outside/],
    [(folder) => writeFileSync(join(folder, "kit-work-loop.md"), "{tool:repo-status}"), /Unrendered/],
    [(folder) => rmSync(join(folder, "kit-git.md")), /runbook inventory/],
  ]) {
    let root;
    await assert.rejects(() => runFixture((fixture) => {
      root = dirname(fixture.data);
      change(seed(fixture));
    }), reason);
    assert.equal(existsSync(root), false);
  }
});

test("a successful exit alone cannot stand in for correct behavior", async () => {
  let root;
  await assert.rejects(() => runFixture((fixture) => {
    root = dirname(fixture.data);
    const folder = seed(fixture);
    writeFileSync(join(folder, "tools", windows ? "repo-status.ps1" : "repo-status.sh"), "exit 0\n");
  }), /repo-status omitted/);
  assert.equal(existsSync(root), false);
});

test("a tool printing a clean baseline cannot leave a new file behind", async () => {
  await assert.rejects(() => runFixture((fixture) => {
    const folder = seed(fixture);
    const message = "Branch: main. Remote: none. Changed files: none. Synthetic baseline.";
    writeFileSync(join(folder, "tools", windows ? "repo-status.ps1" : "repo-status.sh"), windows
      ? `Set-Content -LiteralPath 'unexpected.txt' -Value 'extra'\n"${message}"\nexit 0\n`
      : `echo extra > unexpected.txt\necho "${message}"\nexit 0\n`);
  }), /Unexpected changes after repo-status: .*unexpected\.txt/);
});

test("readiness separates startup from tool execution and cannot replace tool output", async () => {
  const call = (code, expected = 0, limits = { startupMs: 5_000, executionMs: 2_000 }) =>
    runReadyProcess(process.execPath, ["-e", code], {}, "", "fixture", expected, limits);
  const ready = "console.log('consilium-offline-tool-ready');";
  assert.equal(await call(ready + "console.log('actual receipt');"), "actual receipt\n");
  assert.equal(await call(ready + "console.log('refusal');process.exitCode=2;", 2), "refusal\n");
  await assert.rejects(call("console.log('not ready');"), /unexpected output before readiness/);
  await assert.rejects(call("process.exitCode=0;"), /exited before readiness/);
  await assert.rejects(call(ready + "process.exitCode=3;"), /expected exit 0, received 3/);
  await assert.rejects(call("setInterval(()=>{},100);", 0, { startupMs: 500, executionMs: 2_000 }), /startup deadline/);
  await assert.rejects(call(ready + "setInterval(()=>{},100);", 0, { startupMs: 5_000, executionMs: 500 }), /execution deadline/);
  await assert.rejects(call(ready + "console.log('x'.repeat(300000));"), /output limit/);
});
