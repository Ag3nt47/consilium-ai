import assert from "node:assert/strict";
import { cpSync, existsSync, linkSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import test from "node:test";
import { checkInstalled, chromeDiagnostic, macBrowserProbeModes, pageCheckFailure, renderedPage, runFixture } from "../scripts/check-installed-skills.mjs";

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

test("the installed check requires a specific absolute executable path", () => {
  for (const binary of [undefined, "", "consilium", "./consilium"]) {
    assert.throws(() => checkInstalled(binary), /absolute path/);
  }
});

test("each emitted tool runs in a fresh fixture and reports simulated dependencies separately", () => {
  let root;
  const result = runFixture((fixture) => {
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

test("missing, linked or incorrectly rendered files fail before any tool starts and clean up", () => {
  for (const [change, reason] of [
    [(folder) => rmSync(join(folder, "tools", "edit-file.ps1")), /edit-file\.ps1/],
    [(folder) => linkSync(join(folder, "tools", "edit-file.sh"), join(folder, "alias")), /unlinked regular file/],
    [(folder) => writeFileSync(join(folder, "kit-toolbox.md"), "bash /some/other/tools.sh"), /Runbook points outside/],
    [(folder) => writeFileSync(join(folder, "kit-work-loop.md"), "{tool:repo-status}"), /Unrendered/],
    [(folder) => rmSync(join(folder, "kit-git.md")), /runbook inventory/],
  ]) {
    let root;
    assert.throws(() => runFixture((fixture) => {
      root = dirname(fixture.data);
      change(seed(fixture));
    }), reason);
    assert.equal(existsSync(root), false);
  }
});

test("a successful exit alone cannot stand in for correct behavior", () => {
  let root;
  assert.throws(() => runFixture((fixture) => {
    root = dirname(fixture.data);
    const folder = seed(fixture);
    writeFileSync(join(folder, "tools", windows ? "repo-status.ps1" : "repo-status.sh"), "exit 0\n");
  }), /repo-status omitted/);
  assert.equal(existsSync(root), false);
});

test("a tool printing a clean baseline cannot leave a new file behind", () => {
  assert.throws(() => runFixture((fixture) => {
    const folder = seed(fixture);
    const message = "Branch: main. Remote: none. Changed files: none. Synthetic baseline.";
    writeFileSync(join(folder, "tools", windows ? "repo-status.ps1" : "repo-status.sh"), windows
      ? `Set-Content -LiteralPath 'unexpected.txt' -Value 'extra'\n"${message}"\nexit 0\n`
      : `echo extra > unexpected.txt\necho "${message}"\nexit 0\n`);
  }), /Unexpected changes after repo-status: .*unexpected\.txt/);
});


test("real-browser acceptance needs a trusted absolute executable and fresh rendered output", () => {
  for (const browser of ["", "chrome", "./chrome", tmpdir()]) {
    assert.throws(() => runFixture(() => assert.fail("should not seed"), { browser }), /absolute path/);
  }
  const html = renderedPage();
  const marker = "Rendered offline fixture";
  assert.ok(!html.includes(marker), "raw HTML cannot contain the rendered assertion");
  assert.match(html, /default-src &apos;none&apos;/);
  assert.match(html, /\["Rendered","offline","fixture"\]\.join\(" "\)/);
  assert.ok(!html.includes("Synthetic page fault"));
  assert.ok(renderedPage(true).includes('throw new Error("Synthetic page fault")'));
});

test("browser failure diagnostics report fixed categories without revealing paths or logs", () => {
  const sensitive = "/private-runner/fixture-not-for-logs";
  assert.equal(pageCheckFailure("The browser failed while checking " + sensitive), "browser process failed");
  assert.equal(pageCheckFailure("Nothing answered at " + sensitive), "local target unavailable");
  assert.equal(pageCheckFailure(sensitive), "unclassified page-check result");
  const report = chromeDiagnostic({ status: 1, stdout: "", stderr: "FATAL: sandbox " + sensitive });
  assert.equal(report, "exit 1; rendered heading=no; categories=sandbox or IPC, fatal browser error");
  assert.ok(!report.includes(sensitive));
  assert.equal(chromeDiagnostic({ status: 0, stdout: "<h1>Rendered offline fixture</h1>", stderr: sensitive }),
    "exit 0; rendered heading=yes; categories=none");
  assert.equal(chromeDiagnostic({ error: { code: "ETIMEDOUT", message: sensitive } }),
    "timeout; rendered heading=no; categories=none");
});

test("macOS browser diagnostics change one timing or keychain factor and never weaken containment", () => {
  const modes = macBrowserProbeModes();
  assert.deepEqual(modes.map(mode => mode.name), ["baseline", "longer-virtual-time", "wall-time", "load-only", "mock-keychain"]);
  assert.deepEqual(modes.map(mode => mode.flags), [
    ["--virtual-time-budget=5000"], ["--virtual-time-budget=15000"], ["--timeout=5000"],
    [], ["--virtual-time-budget=5000", "--use-mock-keychain"],
  ]);
  assert.ok(modes.every(mode => mode.flags.every(flag => !flag.includes("no-sandbox") && !flag.includes("remote-debugging"))));
  const rendered = "<h1>Rendered offline fixture</h1>";
  const timedOut = chromeDiagnostic({ status: 2, stdout: rendered, stderr: "Page load timed out." });
  assert.equal(timedOut, "exit 2; rendered heading=yes; categories=page load timeout");
  assert.equal(chromeDiagnostic({ status: 2, stdout: rendered, stderr: "Page load failed: private synthetic path" }),
    "exit 2; rendered heading=yes; categories=page load error");
  assert.equal(chromeDiagnostic({ status: 2, stdout: "", stderr: "Abnormal renderer termination." }),
    "exit 2; rendered heading=no; categories=renderer terminated");
});
