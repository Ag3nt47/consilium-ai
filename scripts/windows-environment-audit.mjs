// Exercise the published desktop with a new Git project and synthetic metadata.
// Only the fixture and grading functions run in source tests.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// Read exactly one UI Automation representation of the expanded report. Never
// assemble a pass from fragments belonging to different reads. Some WebViews
// expose an inline code label or a list row only through their text provider.
function clean(parts) {
  assert.ok(Array.isArray(parts) && parts.every(s => typeof s === "string"), "Malformed report text");
  return parts.join(" ").replace(/[•◦▪‣▾▸▶▼\uFFFC]/gu, " ").replace(/\s*·\s*/gu, " · ").replace(/\s+/gu, " ").trim();
}

function inventory(text) {
  return [...text.matchAll(/(?:^|\s)([\w-]+) · (File found|Unavailable)(?=\s|$)/g)];
}

export function gradeAudit({ tools, text, range, leaves }) {
  assert.equal(typeof tools, "string", "Missing tool heading");
  const views = [text, range, leaves].filter(parts => parts != null).map(clean);
  assert(views.length, "Missing report");
  // Prefer the existing static text when complete. A complete but incorrect
  // report must fail, even if another representation would have passed.
  const body = views.find(view => inventory(view).length >= 18) ?? views[0];
  const once = (value, label) => {
    const escaped = value.replace(/[.*+?^$()|[\]\\]/g, "\\$&");
    const count = body.match(new RegExp("(?:^|\\s)" + escaped + "(?=\\s|$)", "g"))?.length ?? 0;
    assert.equal(count, 1, label);
  };
  const rows = inventory(body);
  const found = rows.filter(row => row[2] === "File found").map(row => row[1]);
  assert.equal(rows.length, 18, "Incomplete tool list. Recognized rows per UIA view " +
    views.map(view => inventory(view).length).join(", "));
  assert.equal(body.match(/· (?:File found|Unavailable)\b/g)?.length, rows.length, "Unpaired tool status");
  assert.equal(new Set(rows.map(row => row[1])).size, rows.length, "Repeated tool");
  const expected = [
    "git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell",
    "pwsh", "claude", "codex", "gemini", "agy", "ollama", "llama-cli", "llama-server", "rpc-server",
  ];
  assert(rows.every(([_, name], i) => name === expected[i]), "Unexpected tool list or order");
  assert(found.includes("git") && found.includes("node"), "Git and Node are installed on the runner");
  assert(tools.toLowerCase().replace(/\s+/g, "") === "tools(" + found.length + "found)", "Tool total differs from its rows");

  once("windows · x86_64", "Windows platform");
  once("audit-project · audit-main · 1 changed", "Tracked Git status for the chat project");
  once("@scope/trial · Requested ^1 · Locked 1.2.3 · Installed 1.2.2 · Installed version differs",
    "The installed version must differ for the scoped package");
  once("alpha · Requested ^3 · Locked 3.1.0 · Installed 3.1.0 · Lockfile mismatch",
    "The devDependency lock declaration must disagree");
  once("Installed version differs", "One installed version discrepancy");
  once("Lockfile mismatch", "One lockfile discrepancy");
  once("registry.local/library/test-ai:trial", "Ollama manifest name");
  return { found: found.length, trackedChanges: 1, dependencies: 2, manifests: 1 };
}

const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");

export function createAuditFixture(temp) {
  const root = mkdtempSync(join(temp, "consilium-audit-"));
  const project = join(root, "audit-project"), profile = join(root, "profile"), models = join(root, "models");
  const id = randomUUID(), now = Date.now();
  const write = (path, data) => {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, typeof data === "string" ? data : JSON.stringify(data), { flag: "wx" });
  };
  const fallback = join(root, "empty-default");
  mkdirSync(fallback);
  write(join(profile, "council.json"), { members: [], local_joined: [], default_workspace: fallback,
    auto_install_updates: false,
    auto_update_agent_clis: false, auto_update_switchblade: false, auto_run_commands: false,
    auto_continue: false, auto_local_backup: false });
  write(join(profile, "custom-ais.json"), []);
  write(join(profile, "conversations", id + ".json"), { id, title: "Audit trial", workspace: project, created: now, updated: now });
  write(join(profile, "conversations", id + ".jsonl"), "");
  write(join(project, ".gitignore"), "node_modules/\n");
  write(join(project, "blue.md"), "Blue\n");
  const dep = "@scope/trial";
  write(join(project, "package.json"), { dependencies: { [dep]: "^1" }, devDependencies: { alpha: "^3" } });
  write(join(project, "package-lock.json"), { lockfileVersion: 3, packages: {
    "": { dependencies: { [dep]: "^1" }, devDependencies: { alpha: "^2" } },
    ["node_modules/" + dep]: { version: "1.2.3" }, "node_modules/alpha": { version: "3.1.0" },
  } });
  const scoped = "node_modules/@scope/trial/package.json", alpha = "node_modules/alpha/package.json";
  write(join(project, scoped), { version: "1.2.2" });
  write(join(project, alpha), { version: "3.1.0" });
  const manifest = join(models, "manifests/registry.local/library/test-ai/trial");
  write(manifest, {});

  const isolation = { GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: join(root, "empty.gitconfig"),
    GIT_CEILING_DIRECTORIES: root, GIT_TERMINAL_PROMPT: "0", GIT_ALLOW_PROTOCOL: "none",
    GIT_TEMPLATE_DIR: join(root, "template"), OLLAMA_MODELS: models, CONSILIUM_DATA: profile,
    WEBVIEW2_USER_DATA_FOLDER: join(root, "webview"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--force-renderer-accessibility" };
  mkdirSync(isolation.GIT_TEMPLATE_DIR);
  const env = { ...Object.fromEntries(Object.entries(process.env).filter(([key]) =>
    !/^(GIT_|GH_|CONSILIUM_|WEBVIEW2_|OLLAMA_)/i.test(key))), ...isolation };
  const git = (...args) => execFileSync("git", args, { cwd: project, env, encoding: "utf8", timeout: 15_000 }).trimEnd();
  git("init", "-q", "-b", "audit-main");
  git("config", "core.autocrlf", "false");
  git("add", ".gitignore", "blue.md", "package.json", "package-lock.json");
  git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.org", "commit", "-qm", "Audit baseline");
  writeFileSync(join(project, "blue.md"), "One tracked edit\n");
  write(join(project, "untracked.txt"), "Must not count as a tracked edit\n");
  const files = [".git/config", ".git/index", ".git/HEAD", ".git/refs/heads/audit-main",
    ".gitignore", "blue.md", "package.json", "package-lock.json", "untracked.txt", scoped, alpha];
  function snapshot() {
    const status = git("--no-optional-locks", "status", "--porcelain=v1", "--branch", "--untracked-files=all").replaceAll("\r\n", "\n");
    assert.equal(status, "## audit-main\n M blue.md\n?? untracked.txt");
    return [...files.map(path => hash(join(project, path))), hash(manifest)];
  }
  return { root, profile, isolation, snapshot };
}

function run() {
  const { GITHUB_ACTIONS, RUNNER_ENVIRONMENT, RUNNER_TEMP, RUNNER_OS, LOCALAPPDATA, APPDATA, SystemRoot } = process.env;
  assert.ok(process.platform === "win32" && RUNNER_OS === "Windows" && GITHUB_ACTIONS === "true"
    && RUNNER_ENVIRONMENT === "github-hosted" && RUNNER_TEMP && APPDATA && LOCALAPPDATA && process.argv.length === 2,
    "Use only on a disposable GitHub-hosted Windows runner");
  assert.ok(!existsSync(join(APPDATA, "consilium", "messaging.json")), "Unexpected messaging profile");
  const exe = join(LOCALAPPDATA, "Consilium", "consilium.exe");
  const installed = hash(exe);
  const temp = realpathSync(RUNNER_TEMP);
  const { root, profile, isolation, snapshot } = createAuditFixture(temp);
  const before = snapshot();
  const pass = /^(APPDATA|LOCALAPPDATA|USERPROFILE|USERNAME|USERDOMAIN|HOMEDRIVE|HOMEPATH|SYSTEMROOT|SYSTEMDRIVE|WINDIR|COMSPEC|PROGRAMDATA|PROGRAMFILES(?:\(X86\))?|PROGRAMW6432|TEMP|TMP|PATH|PATHEXT|PSMODULEPATH|GITHUB_ACTIONS|RUNNER_(ENVIRONMENT|OS|TEMP))$/i;
  const env = { ...Object.fromEntries(Object.entries(process.env).filter(([key]) => pass.test(key))), ...isolation };
  const driver = fileURLToPath(new URL("./windows-environment-audit.ps1", import.meta.url));
  execFileSync(join(SystemRoot, "System32/WindowsPowerShell/v1.0/powershell.exe"),
    ["-NoProfile", "-NonInteractive", "-STA", "-File", driver], { cwd: root, env, timeout: 260_000, stdio: "inherit" });
  assert.equal(realpathSync(root), root);
  assert.deepEqual(snapshot(), before, "Project, Git metadata or model inventory changed");
  assert.equal(hash(exe), installed);
  const council = JSON.parse(readFileSync(join(profile, "council.json"), "utf8"));
  assert.deepEqual(council.members, []);
  assert.equal(council.auto_install_updates, false);
  const report = gradeAudit(JSON.parse(readFileSync(join(root, "report.json"), "utf8")));
  rmSync(root, { recursive: true, maxRetries: 5, retryDelay: 250 });
  console.log(JSON.stringify({ ...report, unchangedFiles: before.length, executableSha256: installed }));
}

if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) run();
