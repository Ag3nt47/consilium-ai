// Live read-only acceptance of the CI-status tool emitted by a pinned Consilium installer.
// The workflow gives this probe its own ephemeral, read-only repository token.
// No personal token, stored gh session, user project, provider or repository write.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, isAbsolute, join } from "node:path";
import { pathToFileURL } from "node:url";

const repo = "Ag3nt47/consilium-ai";
const failed = { sha: "12918e7ede5737c7723e9a9b7b20b9ef8a7b84f2", ref: "ci-fixture-failed",
  id: 164715826225, name: "Rust core (ubuntu-22.04)",
  marker: "gateway::tests::a_tunnel_opens_only_by_the_person_and_ends_with_the_gateway" };
const passed = { sha: "8c0c26dcc73dbc199ee519ff398061283bbc83b9", ref: "ci-fixture-passed" };
const scriptBlobs = { sh: "a6c44bba3bef511d38cdd89712facea321d52cba", ps1: "cdec0f7d803c0539a052fad8b6c59dd8bf39d4bf" };
const windows = process.platform === "win32";
const accepted = new Set(["success", "skipped", "neutral"]);

function requireCheck(condition, message) {
  if (!condition) throw new Error(message);
}
function tool(name) {
  const file = windows ? name + ".exe" : name;
  for (const dir of (process.env.PATH || "").split(delimiter)) {
    if (!isAbsolute(dir)) continue;
    const candidate = join(dir, file);
    if (existsSync(candidate) && lstatSync(realpathSync(candidate)).isFile()) return realpathSync(candidate);
  }
  throw new Error("Required runner program missing: " + name);
}
function run(exe, args, { cwd, env, label, timeout = 45_000 }) {
  const result = spawnSync(exe, args, { cwd, env, encoding: "utf8", windowsHide: true, timeout,
    killSignal: "SIGKILL", maxBuffer: 4 * 1024 * 1024 });
  // Never copy arbitrary GitHub log lines, subprocess errors, or token-bearing env into CI output.
  requireCheck(!result.error && result.status === 0, label + " failed (exit " + (result.status ?? result.error?.code ?? result.signal) + ").");
  return result.stdout.replaceAll("\r\n", "\n");
}
function digest(value) { return createHash("sha256").update(value).digest("hex"); }

export function gradeCiStatus(output, snapshot, fixture) {
  requireCheck(typeof output === "string" && Array.isArray(snapshot) && snapshot.length > 0, "Missing check evidence.");
  const lines = output.split(/\r?\n/);
  requireCheck(lines.includes("Checks for " + fixture.sha.slice(0, 7) + " on " + repo + ":"), "Wrong commit or repository.");
  const failedRows = snapshot.filter(row => row.status === "completed" && !accepted.has(row.conclusion));
  requireCheck(snapshot.every(row => row.status === "completed"), "Pinned fixture is not settled.");
  const actual = lines.map(line => /^\s+(completed)\s+(\S+)\s+(.+?)\s*$/.exec(line))
    .filter(Boolean).map(match => match.slice(1).join("\t")).sort();
  const expected = snapshot.map(row => [row.status, row.conclusion ?? "-", row.name].join("\t")).sort();
  requireCheck(JSON.stringify(actual) === JSON.stringify(expected), "Reported check rows differ from GitHub's live response.");
  if (fixture.id === undefined) {
    requireCheck(failedRows.length === 0 && lines.includes("RESULT: ALL PASSED (" + expected.length + ")."), "Missing all-passed result.");
    return { checks: expected.length, failed: 0, log: "not required" };
  }
  const row = failedRows.find(value => value.id === fixture.id && value.name === fixture.name);
  requireCheck(failedRows.length === 1 && row && lines.includes("RESULT: FAILED (1 of " + expected.length + ")."), "Wrong failed check.");
  const end = lines.indexOf("--- end of the log of: " + fixture.name + " ---");
  const follow = lines.indexOf("Check the first failure before making changes.");
  const link = "Log unavailable for " + fixture.name + ". See " + row.html_url;
  if (end >= 0) {
    const excerpt = lines.slice(end + 1, follow);
    requireCheck(follow > end && excerpt.length <= 40 && excerpt.some(line => line.includes(fixture.marker)), "Missing known real failure in readable log tail.");
    requireCheck(!lines.includes(link), "Ambiguous log and link.");
    return { checks: expected.length, failed: 1, log: "readable known failure" };
  }
  requireCheck(/^https:\/\/github\.com\/Ag3nt47\/consilium-ai\/actions\/runs\/\d+\/job\/\d+$/.test(row.html_url)
    && lines.includes(link) && follow >= 0, "Missing exact failed-job link.");
  return { checks: expected.length, failed: 1, log: "exact job link only" };
}

export function checkInstalledCi(binary, expectedVersion, workflowToken) {
  requireCheck(typeof binary === "string" && isAbsolute(binary) && lstatSync(binary).isFile(), "Supply the installed absolute executable.");
  requireCheck(expectedVersion === "0.6.26", "Update the pinned version and script identity together.");
  requireCheck(typeof workflowToken === "string" && workflowToken.length > 0, "Read-only workflow token unavailable.");
  const gh = tool("gh"), git = tool("git");
  const root = realpathSync(mkdtempSync(join(tmpdir(), "consilium-ci-acceptance-")));
  try {
    const dir = name => { const path = join(root, name); mkdirSync(path, { mode: 0o700 }); return path; };
    const project = dir("project"), home = dir("home"), data = dir("profile"), config = dir("config"), temp = dir("temp");
    const path = [dirname(gh), dirname(git)];
    const env = {
      HOME: home, USER: "fixture", LANG: "C.UTF-8", TMP: temp, TEMP: temp, TMPDIR: temp,
      XDG_RUNTIME_DIR: dir("runtime"), XDG_CONFIG_HOME: config, XDG_DATA_HOME: dir("data"),
      XDG_CACHE_HOME: dir("cache"), XDG_STATE_HOME: dir("state"),
      CONSILIUM_DATA: data, CONSILIUM_SKILLS_DIR: join(data, "skills"),
      GH_CONFIG_DIR: dir("gh-config"), GH_HOST: "github.com", GH_PROMPT_DISABLED: "1",
      GH_NO_UPDATE_NOTIFIER: "1", GH_PAGER: "cat", NO_COLOR: "1",
      GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(home, "empty.gitconfig"),
      GIT_CEILING_DIRECTORIES: root, GIT_ALLOW_PROTOCOL: "none", GIT_TERMINAL_PROMPT: "0",
      GIT_TEMPLATE_DIR: dir("git-template"),
    };
    if (windows) {
      const system = join(process.env.SystemRoot, "System32");
      Object.assign(env, { USERPROFILE: home, USERNAME: "fixture", APPDATA: dir("appdata"), LOCALAPPDATA: dir("localappdata"),
        SystemRoot: process.env.SystemRoot, WINDIR: process.env.SystemRoot, ComSpec: join(system, "cmd.exe"),
        ProgramFiles: process.env.ProgramFiles, PATHEXT: ".COM;.EXE;.BAT;.CMD",
        PSModulePath: join(system, "WindowsPowerShell", "v1.0", "Modules"),
        PSModuleAnalysisCachePath: join(temp, "module-cache"), POWERSHELL_TELEMETRY_OPTOUT: "1" });
      path.push(system);
    } else path.push("/usr/bin", "/bin");
    env.PATH = [...new Set(path)].join(delimiter);
    writeFileSync(join(data, "council.json"), '{"auto_install_updates":false,"members":[]}\n', { mode: 0o600 });
    const invoke = (exe, args, label, extra = env, timeout) => run(exe, args, { cwd: project, env: extra, label, timeout });
    if (!windows) requireCheck(invoke(binary, ["--version"], "Installed version").trim() === "consilium " + expectedVersion, "Installed version mismatch.");
    invoke(binary, ["new", "CI status acceptance fixture"], "Fresh profile");
    const ext = windows ? "ps1" : "sh";
    const script = join(data, "skills", "tools", "ci-status." + ext);
    requireCheck(lstatSync(script).isFile(), "Missing emitted script.");
    const bytes = readFileSync(script);
    const gitBlob = value => createHash("sha1").update("blob " + value.length + "\0").update(value).digest("hex");
    const blob = gitBlob(bytes);
    // Rust's Windows checkout may use CRLF for PowerShell; Bash is forced LF
    // by .gitattributes. Still record the exact emitted bytes and only permit
    // whole-file CRLF normalization for the PowerShell source identity check.
    const text = bytes.toString("utf8");
    const crlf = ext === "ps1" && text.includes("\r\n") && !text.replaceAll("\r\n", "").includes("\n")
      && !text.replaceAll("\r\n", "").includes("\r");
    const sourceBlob = crlf ? gitBlob(Buffer.from(text.replaceAll("\r\n", "\n"))) : blob;
    requireCheck(sourceBlob === scriptBlobs[ext], "Installed ci-status bytes differ from published source.");
    invoke(git, ["init", "-q", "-b", "main"], "Initialize throwaway Git fixture");
    invoke(git, ["remote", "add", "origin", "https://github.com/" + repo + ".git"], "Set known public origin");
    // Fetch exact immutable public objects anonymously. No clone checkout, no hooks,
    // no submodule or LFS invocation, no write to the real repository.
    for (const fixture of [passed, failed]) {
      invoke(git, ["-c", "credential.helper=", "fetch", "--no-tags", "--depth=1", "origin",
        fixture.sha + ":refs/remotes/origin/" + fixture.ref], "Fetch immutable fixture object", { ...env, GIT_ALLOW_PROTOCOL: "https" }, 90_000);
    }
    writeFileSync(join(project, "untouched.txt"), "synthetic sentinel\n");
    const snapshot = () => digest(JSON.stringify([
      digest(readFileSync(join(project, "untouched.txt"))), digest(readFileSync(join(project, ".git", "config"))),
      invoke(git, ["for-each-ref", "--format=%(refname) %(objectname)"], "Inspect local refs"),
      invoke(git, ["status", "--porcelain=v1"], "Inspect worktree"),
    ]));
    const before = snapshot(), results = {};
    // Only this ephemeral child environment receives the workflow token. Neither
    // the app nor Git fetch receives it; the emitted tool has Git transport disabled.
    const live = { ...env, GH_TOKEN: workflowToken };
    for (const fixture of [passed, failed]) {
      const baseline = JSON.parse(invoke(gh, ["api", "repos/" + repo + "/commits/" + fixture.sha + "/check-runs?per_page=100"], "Read exact check results", live));
      requireCheck(baseline.total_count === baseline.check_runs?.length, "Check response is missing a page.");
      let exe = "/bin/bash", args = [script, fixture.sha];
      if (windows) {
        exe = join(env.SystemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
        args = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "RemoteSigned", "-File", script, fixture.sha];
      }
      const output = invoke(exe, args, "Emitted ci-status", live, 90_000);
      requireCheck(!output.includes(workflowToken), "Credential unexpectedly appeared in output.");
      results[fixture.ref] = { commit: fixture.sha, ...gradeCiStatus(output, baseline.check_runs, fixture) };
    }
    requireCheck(snapshot() === before, "The read-only tool changed its project or Git metadata.");
    return { platform: process.platform, arch: process.arch, pinnedVersion: expectedVersion, emittedBlob: blob, sourceBlob, crlfNormalized: crlf,
      emittedSha256: digest(bytes), gh: invoke(gh, ["--version"], "GitHub CLI version").split("\n")[0], results, projectUnchanged: true };
  } finally {
    rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 150 });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  try {
    console.log(JSON.stringify(checkInstalledCi(process.argv[2], process.argv[3], process.env.GH_TOKEN), null, 2));
  } catch (error) {
    // Error text comes from bounded local assertions only. Never print captured logs.
    console.error(error instanceof SyntaxError ? "Unable to parse the GitHub check response." : error.message);
    process.exitCode = 1;
  }
}
