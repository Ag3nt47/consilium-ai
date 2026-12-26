// Builds and stages one committed Consilium change without needing GitHub, then records the exact
// commit for the running app to publish as a PR when this computer reconnects. The published branch
// never moves main directly: the ordinary GitHub checks and council review remain the merge gate.
//
// Usage: npm run update:offline -- --title "Short description"
import { execFileSync } from "node:child_process";
import {
  closeSync,
  chmodSync,
  existsSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { homedir, hostname, platform } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const LEDGER_VERSION = 1;
export const MAX_CANDIDATES = 32;
export const TRUSTED_REMOTES = new Set([
  "https://github.com/Ag3nt47/consilium-ai",
  "https://github.com/Ag3nt47/consilium-ai.git",
  "git@github.com:Ag3nt47/consilium-ai.git", // consilium-allow-secret-scan (trusted GitHub SSH remote)
  "ssh://git@github.com/Ag3nt47/consilium-ai.git", // consilium-allow-secret-scan (trusted GitHub SSH URL)
]);

const ROOT = resolve(fileURLToPath(new URL("..", import.meta.url)));
const APP_ID = "io.github.ag3nt47.consilium";
const OS = platform();
const DATA = process.env.CONSILIUM_DATA || (
  OS === "darwin"
    ? join(homedir(), "Library", "Application Support", APP_ID)
    : OS === "win32"
      ? join(process.env.APPDATA || join(homedir(), "AppData", "Roaming"), APP_ID)
      : join(process.env.XDG_DATA_HOME || join(homedir(), ".local", "share"), APP_ID)
);
const QUEUE_DIR = join(DATA, "offline-updates");
const LEDGER = join(QUEUE_DIR, "candidates.json");
const LOCK = join(QUEUE_DIR, "candidates.lock");

function fail(message) {
  throw new Error(message);
}

function run(program, args, options = {}) {
  return execFileSync(program, args, {
    cwd: options.cwd || ROOT,
    encoding: "utf8",
    stdio: options.inherit ? "inherit" : ["ignore", "pipe", "pipe"],
    timeout: options.timeout || 15_000,
    env: process.env,
    shell: options.shell || false,
  })?.trim?.() ?? "";
}

/**
 * How to start npm: `[program, args, options]` for execFileSync. On Windows npm is a script
 * (npm.cmd), which Node starts only through the shell. The arguments are fixed words of this file.
 */
export function npmCall(args, os = OS) {
  return os === "win32" ? [["npm", ...args].join(" "), [], { shell: true }] : ["npm", args, {}];
}

function git(args, options = {}) {
  return run("git", args, options);
}

export function safePart(value, fallback = "computer") {
  let safe = String(value || "")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/\.{2,}/g, "-")
    .replace(/^[._-]+|[._-]+$/g, "")
    .slice(0, 40);
  if (safe.endsWith(".lock")) safe = `${safe.slice(0, -5)}-lock`;
  return safe || fallback;
}

export function publishBranch(device, commit, queuedAtMs) {
  if (!/^[0-9a-f]{40}$/i.test(commit)) fail("The offline candidate needs a full Git commit id.");
  const stamp = new Date(queuedAtMs).toISOString().replace(/[-:]/g, "").replace(/\..+/, "").toLowerCase();
  return `ai/offline/${safePart(device)}/${stamp}-${commit.slice(0, 12).toLowerCase()}`;
}

export function validCandidate(candidate) {
  return Boolean(candidate &&
    candidate.schema === LEDGER_VERSION &&
    typeof candidate.repo === "string" && candidate.repo.length > 0 &&
    TRUSTED_REMOTES.has(candidate.remote) &&
    /^[0-9a-f]{40}$/i.test(candidate.commit) &&
    /^[0-9a-f]{40}$/i.test(candidate.base_commit) &&
    candidate.target_branch === "main" &&
    /^ai\/offline\/[a-z0-9._-]+\/[a-z0-9._-]+$/i.test(candidate.publish_branch) &&
    !candidate.publish_branch.includes("..") &&
    !candidate.publish_branch.split("/").some((part) => part.toLowerCase().endsWith(".lock")) &&
    typeof candidate.title === "string" && candidate.title.length > 0 && candidate.title.length <= 120 &&
    !/[\r\n]/.test(candidate.title) &&
    ["pending", "publishing", "published", "failed"].includes(candidate.state) &&
    Number.isSafeInteger(candidate.queued_at_ms) && candidate.queued_at_ms > 0 &&
    typeof candidate.local_branch === "string" && candidate.local_branch.length <= 200 &&
    typeof candidate.detail === "string" && candidate.detail.length <= 500 &&
    Array.isArray(candidate.checks) && candidate.checks.length >= 3 && candidate.checks.length <= 16 &&
    candidate.checks.every((check) => check && typeof check.name === "string" && check.name.length <= 80 && check.ok === true));
}

export function stagedMatches(stamp, version, commit, buildNumber) {
  const stagedCommit = typeof stamp?.commit === "string" ? stamp.commit : "";
  return stamp?.version === version &&
    stamp?.number === buildNumber &&
    stagedCommit.length >= 7 &&
    !stagedCommit.includes("+dirty") &&
    commit.toLowerCase().startsWith(stagedCommit.toLowerCase());
}

export function upsertCandidate(ledger, candidate) {
  const current = ledger && ledger.version === LEDGER_VERSION && Array.isArray(ledger.candidates)
    ? ledger.candidates.filter(validCandidate)
    : [];
  const at = current.findIndex((item) => item.commit.toLowerCase() === candidate.commit.toLowerCase());
  if (at >= 0) {
    // The same commit is still the same PR, even after rebuilding it from another worktree.
    current[at] = {
      ...current[at],
      repo: candidate.repo,
      remote: candidate.remote,
      local_branch: candidate.local_branch,
      checks: candidate.checks,
    };
  } else {
    current.push(candidate);
  }
  return { version: LEDGER_VERSION, candidates: current.slice(-MAX_CANDIDATES) };
}

function acquireLock() {
  mkdirSync(QUEUE_DIR, { recursive: true, mode: 0o700 });
  try {
    const fd = openSync(LOCK, "wx", 0o600);
    writeFileSync(fd, `${process.pid}\n`);
    closeSync(fd);
  } catch (error) {
    fail(`The offline-update queue is busy (${error.code || error.message}). Try again shortly.`);
  }
  return () => rmSync(LOCK, { force: true });
}

function readLedger() {
  try {
    return JSON.parse(readFileSync(LEDGER, "utf8"));
  } catch {
    try {
      return JSON.parse(readFileSync(`${LEDGER}.bak`, "utf8"));
    } catch {
      return { version: LEDGER_VERSION, candidates: [] };
    }
  }
}

function writeLedger(ledger) {
  const tmp = join(QUEUE_DIR, `candidates.${process.pid}.tmp`);
  const backup = `${LEDGER}.bak`;
  writeFileSync(tmp, `${JSON.stringify(ledger, null, 2)}\n`, { mode: 0o600 });
  if (OS !== "win32") chmodSync(tmp, 0o600);
  rmSync(backup, { force: true });
  if (existsSync(LEDGER)) renameSync(LEDGER, backup);
  try {
    renameSync(tmp, LEDGER);
    rmSync(backup, { force: true });
  } catch (error) {
    if (existsSync(backup) && !existsSync(LEDGER)) renameSync(backup, LEDGER);
    throw error;
  }
}

function argument(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

function check(name, [program, args, options], timeout) {
  const started = Date.now();
  console.log(`\n== ${name}`);
  run(program, args, { ...options, inherit: true, timeout });
  return { name, ok: true, completed_at_ms: Date.now(), duration_ms: Date.now() - started };
}

function prepare() {
  const top = git(["rev-parse", "--show-toplevel"]);
  if (resolve(top) !== ROOT) fail(`Run this command from the Consilium source worktree (${ROOT}).`);
  const branch = git(["branch", "--show-current"]);
  if (!branch || branch === "main" || branch === "master") {
    fail("Offline updates must be committed on an isolated feature branch, never directly on main.");
  }
  const dirty = git(["status", "--porcelain", "--untracked-files=all"]);
  if (dirty) fail("Commit every tracked and untracked change before building an offline update.");
  const commit = git(["rev-parse", "HEAD"]);
  const base = git(["merge-base", "HEAD", "refs/remotes/origin/main"]);
  git(["merge-base", "--is-ancestor", base, commit]);
  const remote = git(["remote", "get-url", "origin"]);
  if (!TRUSTED_REMOTES.has(remote)) fail(`Refusing to publish an offline update from untrusted origin ${JSON.stringify(remote)}.`);
  const queuedAtMs = Date.now();
  const version = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8")).version;
  const title = (argument("--title") || git(["show", "-s", "--format=%s", commit])).trim().slice(0, 120);
  if (!title || /[\r\n]/.test(title)) fail("The offline update title must be one non-empty line.");
  const checks = [
    check("Secret scan", npmCall(["run", "check:secrets"]), 5 * 60_000),
    check("Cross-OS Update Match", npmCall(["run", "update:match"]), 5 * 60_000),
    check("Frontend and workflow tests", npmCall(["test"]), 30 * 60_000),
    check("Offline desktop build and staging", [process.execPath, ["scripts/stage-update.mjs"], {}], 2 * 60 * 60_000),
  ];
  const after = git(["status", "--porcelain", "--untracked-files=all"]);
  if (after) fail("A validation or build step changed the worktree; the staged build was not queued for publication.");
  const buildNumber = Number(git(["rev-list", "--count", commit])) || 0;
  const stamp = JSON.parse(readFileSync(join(DATA, "update", "BUILD.json"), "utf8"));
  if (!stagedMatches(stamp, version, commit, buildNumber)) {
    fail("The staged build stamp does not match the clean commit that passed the offline gates.");
  }
  const candidate = {
    schema: LEDGER_VERSION,
    id: commit.slice(0, 12).toLowerCase(),
    repo: ROOT,
    remote,
    commit: commit.toLowerCase(),
    base_commit: base.toLowerCase(),
    local_branch: branch,
    publish_branch: publishBranch(hostname(), commit, queuedAtMs),
    target_branch: "main",
    title,
    version,
    build_number: buildNumber,
    queued_at_ms: queuedAtMs,
    checks,
    state: "pending",
    detail: "Built, tested, and staged locally; waiting for this build to start.",
  };
  if (!validCandidate(candidate)) fail("The completed build did not produce a valid offline-update record.");
  const unlock = acquireLock();
  try {
    writeLedger(upsertCandidate(readLedger(), candidate));
  } finally {
    unlock();
  }
  console.log(`\nStaged ${version} from ${commit.slice(0, 12)} and queued ${candidate.publish_branch}.`);
  console.log("Consilium will install it using the existing Update Now/automatic-install setting.");
  console.log("After this build starts and GitHub is reachable, Consilium will publish its exact commit through a PR targeting main.");
}

function status() {
  const candidates = readLedger().candidates?.filter(validCandidate) || [];
  if (!candidates.length) {
    console.log("No offline update candidates are queued.");
    return;
  }
  for (const item of candidates) {
    console.log(`${item.commit.slice(0, 12)} ${item.state.padEnd(10)} ${item.publish_branch}${item.pr_url ? ` ${item.pr_url}` : ""}`);
    if (item.detail) console.log(`  ${item.detail}`);
  }
}

function main() {
  const command = process.argv[2] || "prepare";
  if (command === "prepare") prepare();
  else if (command === "status") status();
  else fail("Usage: node scripts/offline-update.mjs prepare [--title <title>] | status");
}

const invoked = process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url;
if (invoked) {
  try {
    main();
  } catch (error) {
    console.error(`Offline update stopped: ${error.message || error}`);
    process.exitCode = 1;
  }
}

export const pathsForTests = { root: ROOT, ledger: LEDGER, lock: LOCK, queueDir: QUEUE_DIR };
