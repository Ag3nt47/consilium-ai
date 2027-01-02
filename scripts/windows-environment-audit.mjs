// Drive the installed Windows Settings panel with only synthetic local data.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { isAbsolute, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// UI Automation can split one paragraph into separate names around inline code.
// Only compare the visible report, never the rest of Settings or the WebView.
export function verifyReport({ parts, tools }) {
  const text = parts.join(" ").replace(/\s*·\s*/g, " · ").replace(/\s+/g, " ").trim();
  const once = (expected, label) => assert.equal((" " + text + " ").split(" " + expected + " ").length, 2, label);
  once("windows · x86_64", "Windows platform");
  once("audit-project · audit-main · 1 changed", "Tracked Git status for the chat project");
  once("@scope/trial · Requested ^1 · Locked 1.2.3 · Installed 1.2.2 · Installed version differs",
    "The installed version must differ for the scoped package");
  once("alpha · Requested ^3 · Locked 3.1.0 · Installed 3.1.0 · Lockfile mismatch",
    "The devDependency lock declaration must disagree");
  once("Installed version differs", "One installed version discrepancy");
  once("Lockfile mismatch", "One lockfile discrepancy");
  assert.equal(text.match(/(?:^|\s)registry\.local\/library\/test-ai:trial(?=\s|$)/g)?.length, 1, "Ollama manifest name");

  const rows = [...text.matchAll(/\b([\w-]+) · (File found|Unavailable)\b/g)];
  const found = rows.filter(row => row[2] === "File found").map(row => row[1]);
  assert.equal(rows.length, 18, "Incomplete tool list");
  assert.equal(new Set(rows.map(row => row[1])).size, rows.length, "Repeated tool");
  assert.deepEqual(rows.map(row => row[1]), [
    "git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell",
    "pwsh", "claude", "codex", "gemini", "agy", "ollama", "llama-cli", "llama-server", "rpc-server",
  ], "Unexpected tool list");
  assert(found.includes("git") && found.includes("node"), "Git and Node are installed on the runner");
  assert.equal(tools.toLowerCase(), "tools (" + found.length + " found)", "Tool total differs from its rows");
  return found.length;
}

const write = (path, data) => writeFile(path, data, { flag: "wx" });
const json = (path, data) => write(path, JSON.stringify(data) + "\n");

async function prepare(root) {
  const project = join(root, "audit-project");
  const fallback = join(root, "empty-default");
  const profile = join(root, "profile");
  const chats = join(profile, "conversations");
  const manifests = join(root, "models", "manifests", "registry.local", "library", "test-ai");
  const modules = join(project, "node_modules");
  const scoped = join(modules, "@scope", "trial");
  const alpha = join(modules, "alpha");
  for (const folder of [chats, fallback, manifests, scoped, alpha]) await mkdir(folder, { recursive: true });

  const id = randomUUID();
  const now = Date.now();
  await json(join(chats, id + ".json"), { id, title: "Audit fixture", created: now, updated: now, workspace: project });
  await write(join(chats, id + ".jsonl"), "");
  await json(join(profile, "council.json"), {
    members: [], local_joined: [], default_workspace: fallback,
    auto_install_updates: false, auto_update_agent_clis: false, auto_update_switchblade: false,
    auto_local_backup: false, auto_run_commands: false, auto_continue: false,
  });
  await json(join(profile, "custom-ais.json"), []);
  await json(join(manifests, "trial"), {});

  const dependencies = { "@scope/trial": "^1" };
  await json(join(project, "package.json"), { dependencies, devDependencies: { alpha: "^3" } });
  await json(join(project, "package-lock.json"), { packages: {
    "": { dependencies, devDependencies: { alpha: "^2" } },
    "node_modules/@scope/trial": { version: "1.2.3" },
    "node_modules/alpha": { version: "3.1.0" },
  } });
  await json(join(scoped, "package.json"), { version: "1.2.2" });
  await json(join(alpha, "package.json"), { version: "3.1.0" });
  await write(join(project, ".gitignore"), "node_modules/\n");
  await write(join(project, "tracked.txt"), "original\n");

  const git = (...args) => execFileSync("git", ["--no-optional-locks", ...args], {
    cwd: project, encoding: "utf8", timeout: 15_000,
  }).replaceAll("\r\n", "\n");
  git("init", "--quiet", "-b", "audit-main");
  git("config", "core.autocrlf", "false");
  git("add", "--all");
  git("-c", "user.name=Audit fixture", "-c", "user.email=audit@example.com", "commit", "--quiet", "-m", "Fixture");
  await writeFile(join(project, "tracked.txt"), "a longer tracked change\n");
  await write(join(project, "untracked.txt"), "must not count\n");

  // Check the same inputs on either side of the entire process, including
  // ignored npm metadata, the Git index and a file the audit must not count.
  const inputs = [
    ".gitignore", ".git/config", ".git/HEAD", ".git/index", ".git/refs/heads/audit-main",
    "tracked.txt", "untracked.txt", "package.json", "package-lock.json",
    "node_modules/@scope/trial/package.json", "node_modules/alpha/package.json",
  ].map(name => join(project, name)).concat(join(manifests, "trial"));
  return async () => {
    assert.equal(git("status", "--short", "--branch"), "## audit-main\n M tracked.txt\n?? untracked.txt\n");
    return Promise.all(inputs.map(async file => createHash("sha256").update(await readFile(file)).digest("hex")));
  };
}

async function main() {
  const env = process.env;
  assert(process.platform === "win32" && env.RUNNER_OS === "Windows" && env.GITHUB_ACTIONS === "true"
    && env.RUNNER_ENVIRONMENT === "github-hosted" && isAbsolute(env.RUNNER_TEMP ?? ""),
    "Only a disposable hosted Windows desktop may run this trial");
  const root = await mkdtemp(join(await realpath(env.RUNNER_TEMP), "consilium-audit-"));
  const snapshot = await prepare(root);
  const before = await snapshot();
  const driver = fileURLToPath(new URL("./windows-environment-audit.ps1", import.meta.url));
  execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-STA", "-File", driver, "-Fixture", root],
    { timeout: 300_000, stdio: "inherit" });
  assert.deepEqual(await snapshot(), before, "An audit fixture input changed");
  const found = verifyReport(JSON.parse(await readFile(join(root, "report.json"), "utf8")));
  assert.equal(await realpath(root), root, "Fixture directory replaced");
  await rm(root, { recursive: true, maxRetries: 5, retryDelay: 250 });
  console.log("Verified audit-project on audit-main, one tracked change,", found, "tools found,",
    "two distinct dependency discrepancies, one manifest and", before.length, "unchanged SHA-256 digests.");
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
