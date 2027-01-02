// Run the trusted packaged app's CLI, then the scripts it actually emitted.
// This file can be copied to a test machine without a source checkout or npm install.
import { spawnSync } from "node:child_process";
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
export function runFixture(seed, { browser } = {}) {
  if (browser !== undefined) {
    requireCheck(typeof browser === "string" && isAbsolute(browser) && existsSync(browser)
      && lstatSync(realpathSync(browser)).isFile(), "Supply an absolute path to a trusted installed browser.");
    browser = realpathSync(browser);
  }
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
    return exerciseSkills(fixture, browser);
  } finally {
    rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
  }
}

// The hosted fixture is synthetic, but browser diagnostics can still contain
// runner paths. Emit only fixed categories, not the browser or shell log.
export function pageCheckFailure(stdout) {
  const categories = [
    ["No browser that can run without a window", "browser unavailable"],
    ["Could not prepare a temporary browser profile.", "temporary profile failed"],
    ["The browser did not finish loading ", "browser timeout"],
    ["Nothing answered at ", "local target unavailable"],
    ["The browser failed while checking ", "browser process failed"],
    ["The browser gave no page for ", "no DOM returned"],
    ["No such file:", "fixture missing"],
    ["Invalid page address.", "invalid address"],
    ["page-check opens this project's own pages only", "external address refused"],
  ];
  return categories.find(([prefix]) => stdout.split(/\r?\n/).some(line => line.startsWith(prefix)))?.[1]
    ?? "unclassified page-check result";
}

export function chromeDiagnostic(result) {
  const stderr = result.stderr ?? "";
  const categories = [
    [/ERR_(?:CONNECTION_REFUSED|NAME_NOT_RESOLVED|ADDRESS_UNREACHABLE)/, "network error"],
    [/Page load timed out\./i, "page load timeout"],
    [/Page load failed:/i, "page load error"],
    [/Unexpected renderer destruction|Abnormal renderer termination/i, "renderer terminated"],
    [/sandbox|seatbelt|mach port/i, "sandbox or IPC"],
    [/permission denied|operation not permitted/i, "permission"],
    [/dyld|library not loaded/i, "dynamic loader"],
    [/profile|SingletonLock/i, "profile"],
    [/FATAL:/, "fatal browser error"],
  ].filter(([pattern]) => pattern.test(stderr)).map(([, label]) => label);
  const outcome = result.error ? (result.error.code === "ETIMEDOUT" ? "timeout" : "launch error")
    : Number.isInteger(result.status) ? "exit " + result.status : "terminated";
  const rendered = /<h1[^>]*>Rendered offline fixture<\/h1>/i.test(result.stdout ?? "");
  return outcome + "; rendered heading=" + (rendered ? "yes" : "no")
    + "; categories=" + (categories.join(", ") || "none");
}

// Probe one changed flag family at a time. All jobs use a fresh disposable
// profile and the same local synthetic page. A successful alternate probe
// is evidence for diagnosing the original failure, never acceptance.
export function macBrowserProbeModes() {
  return [
    { name: "baseline", flags: ["--virtual-time-budget=5000"] },
    { name: "longer-virtual-time", flags: ["--virtual-time-budget=15000"] },
    { name: "wall-time", flags: ["--timeout=5000"] },
    { name: "load-only", flags: [] },
    { name: "mock-keychain", flags: ["--virtual-time-budget=5000", "--use-mock-keychain"] },
  ];
}

function diagnoseMacBrowser(browser, env, project, target) {
  const version = spawnSync(browser, ["--version"], {
    cwd: project, env, encoding: "utf8", timeout: 10_000, killSignal: "SIGKILL", maxBuffer: 16 * 1024,
  });
  const browserVersion = /^Google Chrome ([0-9]+(?:\.[0-9]+){3})\s*$/.exec(version.stdout ?? "")?.[1] ?? "unknown";
  const reports = [];
  for (const { name, flags } of macBrowserProbeModes()) {
    const work = mkdtempSync(join(env.TMPDIR, "diagnose-browser-"));
    try {
      const args = ["--headless", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
        "--disable-extensions", "--disable-background-networking", "--disable-component-update",
        "--disable-sync", "--no-pings", "--user-data-dir=" + join(work, "profile"),
        ...flags, "--enable-logging=stderr", "--v=0"];
      const result = spawnSync(browser, [...args, "--dump-dom", pathToFileURL(join(project, target)).href],
        { cwd: project, env, encoding: "utf8", timeout: 45_000, killSignal: "SIGKILL", maxBuffer: 256 * 1024 });
      reports.push(name + ": " + chromeDiagnostic(result));
    } finally {
      rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
    }
  }
  return "Chrome " + browserVersion + "; " + reports.join(" | ");
}

function run(cwd, env, executable, args, expected = 0, input = "", label = executable, timeout = 30_000) {
  const result = spawnSync(executable, args, {
    cwd, env, input, windowsHide: true, timeout, killSignal: "SIGKILL",
    encoding: "utf8", maxBuffer: 256 * 1024,
  });
  if (result.error) throw new Error(`${label} failed (${result.error.code})`);
  requireCheck(result.status === expected, `${label} expected exit ${expected}, received ${result.status ?? result.signal}`
    + (label === "page-check" && result.status !== expected ? ` (${pageCheckFailure(result.stdout ?? "")})` : ""));
  return result.stdout.replaceAll("\r\n", "\n");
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
function standIns(bin, env, project, browser) {
  function stub(name, sh, cmd) {
    const path = join(bin, name + (windows ? ".cmd" : ""));
    writeFileSync(path, windows ? "@echo off\r\n" + cmd.replaceAll("\n", "\r\n") : "#!/bin/sh\n" + sh,
      { mode: 0o700, flag: "wx" });
    return path;
  }
  if (browser === undefined) {
    env.ACCEPT_DOM = join(project, "fixture.html");
    env.PAGE_CHECK_BROWSER = stub("fixture-browser", 'cat "$ACCEPT_DOM"\n', 'type "%ACCEPT_DOM%"\n');
  } else {
    env.PAGE_CHECK_BROWSER = browser;
  }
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

// The expected text is not contiguous in the source document. A browser that merely
// prints the file cannot satisfy the positive check. Inline script is synthetic and
// the CSP blocks network resources; there are no links, credentials or user pages.
export function renderedPage(error = false) {
  return '<!doctype html><html lang="en"><head><title>Local sample</title>'
    + '<meta name="viewport" content="width=device-width">'
    + '<meta http-equiv="Content-Security-Policy" content="default-src &apos;none&apos;; script-src &apos;unsafe-inline&apos;">'
    + '</head><body><h1></h1><script>document.querySelector("h1").textContent = '
    + '["Rendered","offline","fixture"].join(" ");'
    + (error ? 'throw new Error("Synthetic page fault");' : '') + '</script></body></html>\n';
}

function exerciseSkills({ env, bin, data, project }, browser) {
  const scripts = inventory(data);
  const git = (...args) => run(project, env, "git", args);
  // Only the disposable project. Keep the output bounded and quote control characters.
  const status = () => git("status", "--porcelain=v1", "--untracked-files=all").slice(0, 300);
  const write = (name, text) => writeFileSync(join(project, name), text);
  function check(name, args, expected, fragments, input = "") {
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
      const discovery = name === "tool-check" ? "$PSModuleAutoLoadingPreference = 'None'; " : "";
      command = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-Command",
        "[string[]]$a = ConvertFrom-Json -InputObject $env:ACCEPT_ARGS; " + discovery +
        "$input | & $env:ACCEPT_SCRIPT @a; exit $LASTEXITCODE"];
    }
    const output = run(project, variables, executable, command, expected, input, name,
      name === "page-check" && browser !== undefined ? 65_000 : 30_000);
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
  check("repo-status", [], 0, ["Branch: main", "Remote: none.", "Changed files: none.", "Synthetic baseline"]);
  const after = status();
  requireCheck(!after, "Unexpected changes after repo-status: " + JSON.stringify(after));
  check("project-check", [], 0, ["Rust (Cargo.toml)", "cargo check", "cargo test"]);
  check("tool-check", [], 0, ["Installed:", "git version"]);
  const replace = "\n---- replace with ----\n";
  check("edit-file", ["fixture.txt"], 0, ["Changed fixture.txt at line 2."], "original" + replace + "$HOME & 100%\n");
  check("edit-file", ["fixture.txt"], 1, ["Found 2 times"], "edge" + replace + "wrong\n");
  requireCheck(regular(join(project, "fixture.txt")) === "edge\r\n$HOME & 100%\r\nedge\r\n", "Unexpected edit or line endings");
  check("repo-status", [], 0, ["not committed:", "fixture.txt"]);
  check("cheat-check", [], 0, ["RESULT: CLEAN"]);
  // Deliberately flawed synthetic test to check that warnings include a file and line.
  write("broken.test.ts", "test.skip('fixture', () => false);\n");
  check("cheat-check", [], 1, ["broken.test.ts:1: skips a test", "RESULT: 1 FOUND"]);
  rmSync(join(project, "broken.test.ts"));
  folder(folder(project, "node_modules"), "sample");
  write("node_modules/sample/index.d.ts", "export function offlineExample(): number;\n");
  check("docs-search", ["offlineExample", "sample"], 0, ["index.d.ts:1:", "RESULT: 1 definition(s)"]);
  write("node_modules/sample/extra.d.cts", "export declare function commonJsExample(): number;\n");
  check("docs-search", ["commonJsExample", "sample"], 0, ["extra.d.cts:1:", "RESULT: 1 definition(s)"]);
  check("docs-search", ["absentName"], 1, ["RESULT: NOT FOUND"]);
  const hook = join(project, ".git", "hooks", "pre-commit");
  check("hooks-setup", [], 0, ["Added the pre-commit hook"]);
  requireCheck(regular(hook).includes("consilium-hook"), "Missing generated hook");
  check("hooks-setup", ["remove"], 0, ["Removed the Consilium hook"]);
  requireCheck(!existsSync(hook), "Generated hook was not removed");
  writeFileSync(hook, "# existing\n");
  check("hooks-setup", [], 1, ["already has a pre-commit hook"]);
  requireCheck(regular(hook) === "# existing\n", "Existing hook overwritten");

  standIns(bin, env, project, browser);
  check("ci-status", [], 1, ["not on github.com"]);
  git("update-ref", "refs/remotes/origin/main", "HEAD");
  // Local metadata only in the disposable repository. No Git transport is enabled.
  git("remote", "add", "origin", "https://github.com/offline/fixture.git");
  check("ci-status", [], 0, ["offline-check", "RESULT: ALL PASSED"]);
  check("page-check", ["https://example.invalid/"], 2, ["own pages only"]);
  if (browser === undefined) {
    write("fixture.html", '<html lang="en"><head><title>Local sample</title></head><body><h1>Offline fixture</h1></body></html>\n');
    check("page-check", ["fixture.html"], 0, ["Page: Local sample", "Offline fixture", "RESULT: OK"]);
  } else {
    const html = renderedPage();
    write("rendered fixture.html", html);
    try {
      check("page-check", ["rendered fixture.html"], 0, ["Page: Local sample", "Rendered offline fixture", "Script errors: none", "RESULT: OK"]);
    } catch (error) {
      // A diagnostic launch distinguishes browser/runner startup from the
      // emitted tool's own handling. It can never turn a failure into a pass.
      if (process.platform === "darwin") {
        let detail = "diagnostic unavailable";
        try { detail = diagnoseMacBrowser(browser, env, project, "rendered fixture.html"); } catch {}
        throw new Error(error.message + "; direct isolated Chrome: " + detail);
      }
      throw error;
    }
    requireCheck(regular(join(project, "rendered fixture.html")) === html, "The rendered page changed on disk.");
    write("rendered fixture.html", renderedPage(true));
    check("page-check", ["rendered fixture.html"], 1, ["Synthetic page fault", "RESULT: PROBLEMS"]);
  }
  write("fixture.html", "<html><body></body></html>\n");
  check("page-check", ["fixture.html"], 1, ["page is blank", "RESULT: PROBLEMS"]);
  check("sandbox-run", ["echo", "fixture"], 0, ["no network", "offline-engine-checked", "RESULT: exit 0"]);
  return { runbooks: runbooks.length, shell: windows ? "PowerShell" : "Bash",
    direct: [...tools.slice(0, 7), ...(browser === undefined ? [] : ["page-check"])],
    simulatedDependencies: { "ci-status": "gh", ...(browser === undefined ? { "page-check": "browser" } : {}), "sandbox-run": "container engine" },
    ...(browser === undefined ? {} : { browserSha256: sha256(browser), browserCases: ["script-rendered local page", "script fault", "blank page", "external URL refused"] }) };
}

export function checkInstalled(binary, options = {}) {
  requireCheck(typeof binary === "string" && isAbsolute(binary) && lstatSync(binary).isFile(),
    "Supply the absolute path to a trusted packaged Consilium executable.");
  const executableSha256 = sha256(binary);
  const result = runFixture(({ env, project }) => {
    run(project, env, binary, ["new", title], 0, "", "Consilium");
  }, options);
  return { platform: process.platform, arch: process.arch, executableSha256, ...result };
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    requireCheck(process.argv.length === 3 || (process.argv.length === 5 && process.argv[3] === "--browser"),
      "Usage: node check-installed-skills.mjs /absolute/path/to/consilium [--browser /absolute/path/to/browser]");
    console.log(JSON.stringify(checkInstalled(process.argv[2], { browser: process.argv[4] }), null, 2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
