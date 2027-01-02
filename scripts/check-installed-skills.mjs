// Run the trusted packaged app's CLI, then the scripts it actually emitted.
// This file can be copied to a test machine without a source checkout or npm install.
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  closeSync, existsSync, lstatSync, mkdirSync, mkdtempSync, openSync, readFileSync,
  readdirSync, readSync, realpathSync, rmSync, symlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join, parse } from "node:path";
import { pathToFileURL } from "node:url";

const windows = process.platform === "win32";
const title = "Offline acceptance fixture";
const tools = ["repo-status", "project-check", "tool-check", "edit-file", "cheat-check",
  "docs-search", "hooks-setup", "ci-status", "page-check", "sandbox-run"];
const kits = ["calculate-and-generate", "debug", "dependencies", "edit-files", "find-code",
  "fix-build-errors", "git", "github", "quant", "run-tests", "start-a-project", "task-handoff",
  "toolbox", "web-resources", "work-loop"];
const runbooks = ["consilium-known-issues.md", ...kits.map((name) => `kit-${name}.md`)];

function requireCheck(ok, message) {
  if (!ok) throw new Error(message);
}

function sha256(file) {
  const hash = createHash("sha256");
  const bytes = Buffer.alloc(1024 * 1024);
  const fd = openSync(file, "r");
  try {
    let n;
    while ((n = readSync(fd, bytes))) hash.update(bytes.subarray(0, n));
    return hash.digest("hex");
  } finally {
    closeSync(fd);
  }
}

function folder(parent, name) {
  const path = join(parent, name);
  mkdirSync(path, { mode: 0o700 });
  return path;
}

function environment(root) {
  const home = folder(root, "home");
  const temp = folder(root, "temp");
  const data = folder(root, "profile");
  const bin = folder(root, "bin");
  const env = {
    HOME: home, USER: "fixture", LANG: "C.UTF-8", PATH: bin,
    TMP: temp, TEMP: temp, TMPDIR: temp, XDG_RUNTIME_DIR: folder(root, "runtime"),
    XDG_CONFIG_HOME: folder(root, "config"), XDG_DATA_HOME: folder(root, "data"),
    XDG_CACHE_HOME: folder(root, "cache"), XDG_STATE_HOME: folder(root, "state"),
    CONSILIUM_DATA: data, CONSILIUM_SKILLS_DIR: join(data, "skills"),
    GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(home, "empty.gitconfig"),
    GIT_CEILING_DIRECTORIES: root, GIT_ALLOW_PROTOCOL: "none", GIT_TERMINAL_PROMPT: "0",
    GIT_TEMPLATE_DIR: folder(root, "empty-git-template"),
  };
  // Do not forward PATH, terminal startup files, user profiles, credentials or Git overrides.
  if (windows) {
    const system = join(process.env.SystemRoot, "System32");
    const git = join(process.env.ProgramFiles, "Git", "cmd");
    requireCheck(existsSync(join(git, "git.exe")), "Git for Windows is required in Program Files.");
    Object.assign(env, {
      USERPROFILE: home, USERNAME: "fixture", HOMEDRIVE: parse(home).root.slice(0, 2), HOMEPATH: home.slice(2),
      APPDATA: folder(home, "roaming"), LOCALAPPDATA: folder(home, "local"),
      SystemRoot: process.env.SystemRoot, WINDIR: process.env.SystemRoot, ComSpec: join(system, "cmd.exe"),
      SystemDrive: parse(system).root.slice(0, 2), ProgramFiles: process.env.ProgramFiles,
      ProgramData: folder(root, "program-data"), PSModuleAnalysisCachePath: join(temp, "module-cache"),
      PATH: [bin, git, system].join(";"), PATHEXT: ".COM;.EXE;.BAT;.CMD",
      PSModulePath: join(system, "WindowsPowerShell", "v1.0", "Modules"),
      POWERSHELL_TELEMETRY_OPTOUT: "1",
    });
  } else {
    for (const name of "awk basename cat chmod cut dirname git grep head id ls mkdir mktemp rm sed sleep sort tail tr wc".split(" ")) {
      const file = ["/usr/bin", "/bin"].map((dir) => join(dir, name)).find(existsSync);
      requireCheck(file, `Missing system program ${name}`);
      symlinkSync(file, join(bin, name));
    }
  }
  writeFileSync(join(data, "council.json"), JSON.stringify({ auto_install_updates: false, members: [] }));
  return { env, bin, data, project: folder(root, "project") };
}

// Tests can supply a deterministic seed function. The command line only uses checkInstalled.
export async function runFixture(seed) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "consilium-offline-")));
  try {
    const fixture = environment(root);
    seed(fixture);
    const { data, project } = fixture;
    requireCheck(lstatSync(project).isDirectory() && readdirSync(project).length === 0,
      "Expected a new empty scratch project");
    requireCheck(lstatSync(data).isDirectory(), "Expected a new private profile");
    const chats = join(data, "conversations");
    requireCheck(lstatSync(chats).isDirectory(), "The isolated conversation folder was not created");
    const entries = readdirSync(chats).filter((name) => name.endsWith(".json"));
    requireCheck(entries.length === 1 && JSON.parse(regular(join(chats, entries[0]))).title === title,
      "Consilium did not create the isolated fixture conversation");
    return await exerciseSkills(fixture);
  } finally {
    rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
  }
}

function run(cwd, env, executable, args, expected = 0, input = "", label = executable) {
  const result = spawnSync(executable, args, {
    cwd, env, input, windowsHide: true, timeout: 30_000, killSignal: "SIGKILL",
    encoding: "utf8", maxBuffer: 256 * 1024,
  });
  if (result.error) throw new Error(`${label} failed (${result.error.code})`);
  requireCheck(result.status === expected, `${label} expected exit ${expected}, received ${result.status ?? result.signal}`);
  return result.stdout.replaceAll("\r\n", "\n");
}

// A cold Windows PowerShell may spend more time loading standard modules than
// running the emitted tool. Keep the original execution budget and a separate,
// bounded startup budget. A readiness line is not an acceptance result.
const readyLine = "consilium-offline-tool-ready";
export function runReadyProcess(executable, args, options, input = "", label = "tool", expected = 0,
  { startupMs = 45_000, executionMs = 30_000 } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(executable, args, { ...options, windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
    let output = "", ready = false, settled = false, bytes = 0, executionTimer;
    const startupTimer = setTimeout(() => fail("startup deadline before readiness"), startupMs);
    function clear() {
      clearTimeout(startupTimer);
      clearTimeout(executionTimer);
    }
    function fail(reason) {
      if (settled) return;
      settled = true;
      clear();
      child.kill("SIGKILL");
      child.stdin.destroy();
      child.stdout.destroy();
      child.stderr.destroy();
      reject(new Error(`${label} failed (${reason})`));
    }
    function count(chunk) {
      bytes += Buffer.byteLength(chunk);
      if (bytes > 256 * 1024) { fail("output limit exceeded"); return false; }
      return !settled;
    }
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => {
      if (!count(chunk)) return;
      output += chunk;
      if (ready) return;
      const newline = output.indexOf("\n");
      if (newline < 0) return;
      if (output.slice(0, newline).replace(/\r$/, "") !== readyLine) {
        return fail("unexpected output before readiness");
      }
      output = output.slice(newline + 1);
      ready = true;
      clearTimeout(startupTimer);
      executionTimer = setTimeout(() => fail("execution deadline after readiness"), executionMs);
    });
    child.stderr.on("data", count); // Do not print potentially sensitive subprocess output.
    child.on("error", (error) => fail(error.code || "launch error"));
    child.stdin.on("error", (error) => fail(error.code || "stdin error"));
    child.on("close", (code, signal) => {
      if (settled) return;
      if (!ready) return fail("exited before readiness");
      if (code !== expected) return fail(`expected exit ${expected}, received ${code ?? signal}`);
      settled = true;
      clear();
      resolve(output.replaceAll("\r\n", "\n"));
    });
    child.stdin.end(input);
  });
}

function regular(path) {
  const stat = lstatSync(path);
  requireCheck(stat.isFile() && stat.nlink === 1 && stat.size > 0 && stat.size <= 256 * 1024,
    `Expected a nonempty, unlinked regular file at ${path}`);
  return readFileSync(path, "utf8");
}

function inventory(data) {
  const library = join(data, "skills");
  const dir = join(library, "tools");
  for (const path of [data, library, dir]) {
    requireCheck(lstatSync(path).isDirectory(), `Expected a real directory at ${path}`);
  }
  requireCheck(readdirSync(library).filter((name) => name.endsWith(".md")).length === runbooks.length,
    "Unexpected runbook inventory. Review the coverage list.");
  const docs = runbooks.map((name) => regular(join(library, name)));
  requireCheck(!docs.some((s) => /\{(?:shell|tools|tool:[^}]+)\}/.test(s)), "Unrendered runbook placeholder");
  const toolbox = docs[runbooks.indexOf("kit-toolbox.md")];
  const scripts = {};
  for (const name of tools) {
    for (const ext of ["sh", "ps1"]) regular(join(dir, `${name}.${ext}`));
    const file = join(dir, name + (windows ? ".ps1" : ".sh"));
    requireCheck(toolbox.includes(`${windows ? "&" : "bash"} "${file}"`), `Runbook points outside the emitted ${name} script`);
    scripts[name] = file;
  }
  requireCheck(readdirSync(dir).length === tools.length * 2, "Unexpected toolbox contents. Review the coverage list.");
  return scripts;
}

// Real external programs never handle these calls. Simulate the formats the emitted tools parse.
function standIns(bin, env, project) {
  function stub(name, sh, cmd) {
    const path = join(bin, name + (windows ? ".cmd" : ""));
    writeFileSync(path, windows ? "@echo off\r\n" + cmd.replaceAll("\n", "\r\n") : "#!/bin/sh\n" + sh,
      { mode: 0o700, flag: "wx" });
    return path;
  }
  env.ACCEPT_DOM = join(project, "fixture.html");
  env.PAGE_CHECK_BROWSER = stub("fixture-browser", 'cat "$ACCEPT_DOM"\n', 'type "%ACCEPT_DOM%"\n');
  stub("gh", 'test "$1" = api || exit 9\nprintf "1\\tcompleted\\tsuccess\\toffline-check\\t-\\n"\n',
    'if not "%~1"=="api" exit /b 9\necho {"check_runs":[{"id":1,"status":"completed","conclusion":"success","name":"offline-check"}]}\n');
  stub("docker", `case "$1" in
  info|image) exit 0 ;;
  run) test "$2 $3 $4 $5 $6 $7 $8" = "--rm --network none --cap-drop ALL --security-opt no-new-privileges" || exit 9 ;;
  *) exit 9 ;;
esac
echo offline-engine-checked
`, `if "%~1"=="info" exit /b 0
if "%~1"=="image" exit /b 0
if not "%~1 %~2 %~3 %~4 %~5 %~6 %~7 %~8"=="run --rm --network none --cap-drop ALL --security-opt no-new-privileges" exit /b 9
echo offline-engine-checked
`);
}

async function exerciseSkills({ env, bin, data, project }) {
  const scripts = inventory(data);
  const git = (...args) => run(project, env, "git", args, 0, "", `git ${args[0]}`);
  // Only the disposable project. Keep the output bounded and quote control characters.
  const status = () => git("status", "--porcelain=v1", "--untracked-files=all").slice(0, 300);
  const write = (name, text) => writeFileSync(join(project, name), text);
  async function check(name, args, expected, fragments, input = "") {
    const variables = { ...env };
    let executable = "/bin/bash";
    let command = [scripts[name], ...args];
    if (windows) {
      executable = join(env.SystemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
      // Pass all paths and arguments as data. The edit script reads PowerShell's pipeline.
      variables.ACCEPT_SCRIPT = scripts[name];
      variables.ACCEPT_ARGS = JSON.stringify(args);
      // Older packaged tool-check scripts call Get-Command for many absent tools.
      // Once ConvertFrom-Json has loaded Utility, avoid searching unrelated
      // PowerShell modules for those names. Keep the same PATH and version probes.
      const discovery = ["tool-check", "repo-status"].includes(name) ? "$PSModuleAutoLoadingPreference = 'None'; " : "";
      command = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command",
        "Import-Module Microsoft.PowerShell.Management,Microsoft.PowerShell.Utility -ErrorAction Stop; " +
        "[string[]]$a = ConvertFrom-Json -InputObject $env:ACCEPT_ARGS; " + discovery +
        "[Console]::Out.WriteLine('" + readyLine + "'); $input | & $env:ACCEPT_SCRIPT @a; exit $LASTEXITCODE"];
    }
    const output = windows
      ? await runReadyProcess(executable, command, { cwd: project, env: variables }, input, name, expected)
      : run(project, variables, executable, command, expected, input, name);
    for (const fragment of fragments) {
      if (output.includes(fragment)) continue;
      const detail = name === "repo-status"
        ? ` Git status: ${JSON.stringify(status())}. Tool output: ${JSON.stringify(output.slice(0, 500))}.` : "";
      throw new Error(`${name} omitted ${JSON.stringify(fragment)}.${detail}`);
    }
  }
  git("init", "-q", "-b", "main");
  git("config", "core.autocrlf", "false");
  write("Cargo.toml", '[package]\nname = "fixture"\n');
  write("fixture.txt", "edge\r\noriginal\r\nedge\r\n");
  git("add", "Cargo.toml", "fixture.txt");
  git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.org", "commit", "-qm", "Synthetic baseline");
  const before = status();
  requireCheck(!before, "Unexpected changes before repo-status: " + JSON.stringify(before));
  await check("repo-status", [], 0, ["Branch: main", "Remote: none.", "Changed files: none.", "Synthetic baseline"]);
  const after = status();
  requireCheck(!after, "Unexpected changes after repo-status: " + JSON.stringify(after));
  await check("project-check", [], 0, ["Rust (Cargo.toml)", "cargo check", "cargo test"]);
  await check("tool-check", [], 0, ["Installed:", "git version"]);
  const replace = "\n---- replace with ----\n";
  await check("edit-file", ["fixture.txt"], 0, ["Changed fixture.txt at line 2."], "original" + replace + "$HOME & 100%\n");
  await check("edit-file", ["fixture.txt"], 1, ["Found 2 times"], "edge" + replace + "wrong\n");
  requireCheck(regular(join(project, "fixture.txt")) === "edge\r\n$HOME & 100%\r\nedge\r\n", "Unexpected edit or line endings");
  await check("repo-status", [], 0, ["not committed:", "fixture.txt"]);
  await check("cheat-check", [], 0, ["RESULT: CLEAN"]);
  // Deliberately flawed synthetic test to check that warnings include a file and line.
  write("broken.test.ts", "test.skip('fixture', () => false);\n");
  await check("cheat-check", [], 1, ["broken.test.ts:1: skips a test", "RESULT: 1 FOUND"]);
  rmSync(join(project, "broken.test.ts"));
  folder(folder(project, "node_modules"), "sample");
  write("node_modules/sample/index.d.ts", "export function offlineExample(): number;\n");
  await check("docs-search", ["offlineExample", "sample"], 0, ["index.d.ts:1:", "RESULT: 1 definition(s)"]);
  write("node_modules/sample/extra.d.cts", "export declare function commonJsExample(): number;\n");
  await check("docs-search", ["commonJsExample", "sample"], 0, ["extra.d.cts:1:", "RESULT: 1 definition(s)"]);
  await check("docs-search", ["absentName"], 1, ["RESULT: NOT FOUND"]);
  const hook = join(project, ".git", "hooks", "pre-commit");
  await check("hooks-setup", [], 0, ["Added the pre-commit hook"]);
  requireCheck(regular(hook).includes("consilium-hook"), "Missing generated hook");
  await check("hooks-setup", ["remove"], 0, ["Removed the Consilium hook"]);
  requireCheck(!existsSync(hook), "Generated hook was not removed");
  writeFileSync(hook, "# existing\n");
  await check("hooks-setup", [], 1, ["already has a pre-commit hook"]);
  requireCheck(regular(hook) === "# existing\n", "Existing hook overwritten");

  standIns(bin, env, project);
  await check("ci-status", [], 1, ["not on github.com"]);
  git("update-ref", "refs/remotes/origin/main", "HEAD");
  // Local metadata only in the disposable repository. No Git transport is enabled.
  git("remote", "add", "origin", "https://github.com/offline/fixture.git");
  await check("ci-status", [], 0, ["offline-check", "RESULT: ALL PASSED"]);
  await check("page-check", ["https://example.invalid/"], 2, ["own pages only"]);
  write("fixture.html", '<html lang="en"><head><title>Local sample</title></head><body><h1>Offline fixture</h1></body></html>\n');
  await check("page-check", ["fixture.html"], 0, ["Page: Local sample", "Offline fixture", "RESULT: OK"]);
  write("fixture.html", "<html><body></body></html>\n");
  await check("page-check", ["fixture.html"], 1, ["page is blank", "RESULT: PROBLEMS"]);
  await check("sandbox-run", ["echo", "fixture"], 0, ["no network", "offline-engine-checked", "RESULT: exit 0"]);
  return { runbooks: runbooks.length, shell: windows ? "PowerShell" : "Bash",
    direct: tools.slice(0, 7), simulatedDependencies: { "ci-status": "gh", "page-check": "browser", "sandbox-run": "container engine" } };
}

export async function checkInstalled(binary) {
  requireCheck(typeof binary === "string" && isAbsolute(binary) && lstatSync(binary).isFile(),
    "Supply the absolute path to a trusted packaged Consilium executable.");
  const executableSha256 = sha256(binary);
  const result = await runFixture(({ env, project }) => {
    run(project, env, binary, ["new", title], 0, "", "Consilium");
  });
  return { platform: process.platform, arch: process.arch, executableSha256, ...result };
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    requireCheck(process.argv.length === 3, "Usage: node check-installed-skills.mjs /absolute/path/to/consilium");
    console.log(JSON.stringify(await checkInstalled(process.argv[2]), null, 2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
