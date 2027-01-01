#!/usr/bin/env node
// Cleans up marked temporary workspaces, build output and leftover artifacts
// so the host computer does not get bogged down or run out of disk space.
//
// Usage:
//   node scripts/clean.mjs            Safe clean: idle marked temp workspaces, test artifacts, dist/
//   node scripts/clean.mjs --all      Deep clean: includes src-tauri/target build cache and cached repos
//   node scripts/clean.mjs --target   Cleans src-tauri/target Rust build cache
//   node scripts/clean.mjs --repos    Cleans cached GitHub repo shallow clones
//   node scripts/clean.mjs --worktrees  Finished agent worktrees (branches kept) and idle worktree build caches
//   node scripts/clean.mjs --data     App-data upkeep: old session-safety snapshots and stray temporary files
//   node scripts/clean.mjs --long-run Everything a council needs to keep running for days: safe clean, --worktrees, --data
//   node scripts/clean.mjs --post-update Idle checkout output and configured Cargo builds
//   node scripts/clean.mjs --watch-start Run the same narrow cleanup each time the desktop app starts
//   node scripts/clean.mjs --report   Health report: free disk, long conversations, worktrees; deletes nothing
//   node scripts/clean.mjs --if-due 2 Do nothing unless the last --if-due run was 2 days ago or the disk is nearly full (for the schedule)
//   node scripts/clean.mjs --notify   After a run that mattered, post a summary in the newest conversation for every linked computer
//   node scripts/clean.mjs --force    Ignore minimum age; live turns and builds remain protected
//   node scripts/clean.mjs --dry-run  Lists files and bytes to clean without deleting

import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { appendFileSync, closeSync, constants, existsSync, fstatSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, realpathSync, renameSync, rmSync, statfsSync, statSync, unwatchFile, watchFile, writeFileSync } from "node:fs";
import { homedir, hostname, platform, tmpdir } from "node:os";
import { basename, dirname, join, resolve, win32 } from "node:path";
import { fileURLToPath } from "node:url";
import { WORKTREE_MIN_IDLE_MS, inspectWorktrees, isInside, pruneWorktrees, removeWorktree, runGit, worktreeLastWorkedMs } from "./clean-worktrees.mjs";
import { configuredTargets, inspectBuild } from "./clean-builds.mjs";
import { applyChatWorkspace, chatWorkspaces } from "./clean-chat-workspaces.mjs";

const ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "..");
const ID = "io.github.ag3nt47.consilium";
const OS = platform();

const DATA =
  process.env.CONSILIUM_DATA ||
  (OS === "darwin"
    ? join(homedir(), "Library", "Application Support", ID)
    : OS === "win32"
      ? join(process.env.APPDATA || join(homedir(), "AppData", "Roaming"), ID)
      : join(process.env.XDG_DATA_HOME || join(homedir(), ".local", "share"), ID));

// The agent and signing producers mark only fresh, disposable directories.
const TEMP_OWNER = Buffer.from(ID + "\n");

function tempOwner(path) {
  const dir = lstatSync(path, { bigint: true });
  if (!dir.isDirectory() || !dir.ino) return null;
  if (process.getuid && (dir.uid !== BigInt(process.getuid()) || (dir.mode & 0o022n))) return null;
  const file = join(path, ".consilium-temp-owner");
  const marker = lstatSync(file, { bigint: true });
  if (!marker.isFile() || !marker.ino || marker.nlink !== 1n || marker.dev !== dir.dev ||
      marker.uid !== dir.uid || marker.size !== BigInt(TEMP_OWNER.length)) return null;
  const fd = openSync(file, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0));
  try {
    const opened = fstatSync(fd, { bigint: true });
    if (opened.dev !== marker.dev || opened.ino !== marker.ino || opened.ctimeNs !== marker.ctimeNs) return null;
    const bytes = Buffer.alloc(TEMP_OWNER.length + 1);
    if (readSync(fd, bytes, 0, bytes.length, 0) !== TEMP_OWNER.length ||
        !bytes.subarray(0, TEMP_OWNER.length).equals(TEMP_OWNER)) return null;
    return {
      device: Number(dir.dev),
      identity: [dir.dev, dir.ino, dir.ctimeNs, marker.ino, marker.ctimeNs].join(":"),
    };
  } finally { closeSync(fd); }
}

function temporaryArtifact(path, opts, prior) {
  try {
    const owner = tempOwner(path);
    if (!owner || (prior && prior.tempIdentity !== owner.identity)) return null;
    // Use the strict scan so links, mounts and unreadable subtrees all stop removal.
    const info = inspectPath(path, owner.device);
    if (!info || (prior && (prior.bytes !== info.bytes || prior.newestMtimeMs !== info.newestMtimeMs))) return null;
    if (!opts.force && (opts.nowMs ?? Date.now()) - info.newestMtimeMs < (opts.minAgeMs ?? DEFAULT_MIN_AGE_MS)) return null;
    if (tempOwner(path)?.identity !== owner.identity) return null;
    return { path, category: "temporary artifact", ...info, tempIdentity: owner.identity };
  } catch { return null; }
}

// A full hour avoids mistaking a slow AI turn or release link for abandoned work.
const DEFAULT_MIN_AGE_MS = 60 * 60 * 1000;
const POST_UPDATE_OUTPUTS = [
  ["dist", "frontend build"],
  [".build-tmp", "UI test output"],
  ["test-artifacts", "test artifacts"],
  ["node_modules/.vite", "Vite cache"],
];

// Session-safety snapshots (copies of untracked files taken before Update Now) are kept for a
// week, and the newest few are kept however old they are.
const SAFETY_KEEP_NEWEST = 3;
const SAFETY_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;
// An atomic save writes "<name>.<pid>-<random>.tmp" and renames it; a crash leaves the file behind.
const ATOMIC_TMP = /\.\d+-[0-9a-f]+\.tmp$/;

// Above this, a conversation is reported as long. The chat draws only its newest part, but every
// AI turn still reads the log, so new work is cheaper in a new conversation.
const LONG_CONVERSATION_BYTES = 5 * 1024 * 1024;
const LOW_DISK_BYTES = 15 * 1024 * 1024 * 1024;

// The scheduler checks hourly. Version changes are independent of the regular N-day cadence.
const DAY_MS = 24 * 60 * 60 * 1000;
const LAST_RUN_FILE = "clean-last-run.txt";
const CLEANED_VERSION_FILE = "clean-observed-version.txt";
const LOG_FILE = "clean.log";
const LOG_MAX_BYTES = 512 * 1024;

// A nearly full disk is what bogs the computer down, so it brings a cleanup forward. If the
// cleanup could not free enough, it is not repeated every hour.
const LOW_DISK_RETRY_MS = 12 * 60 * 60 * 1000;
// Close to full, builds and saves start to fail, so the next try comes sooner.
const CRITICAL_DISK_BYTES = 5 * 1024 * 1024 * 1024;
const CRITICAL_DISK_RETRY_MS = 3 * 60 * 60 * 1000;
// `npm ci` makes these again, but it needs a network, so they go only when the disk is low.
const DEPENDENCIES_MIN_IDLE_MS = 3 * DAY_MS;
// A summary goes to the chat only for a run that mattered, so the council is not told about
// every emptied temp folder.
const NOTIFY_MIN_BYTES = 100 * 1024 * 1024;

/** Free bytes on the disk that holds `dir`, or null when the system will not say. */
export function freeDiskBytes(dir, statfs = statfsSync) {
  try {
    const fs = statfs(existsSync(dir) ? dir : homedir());
    return Number(fs.bavail) * Number(fs.bsize);
  } catch {
    return null;
  }
}

/**
 * Why a scheduled cleanup should run now, or null when it should not: "first" (none ran yet),
 * "interval" (the last one was `days` days ago) or "low-disk" (the disk is nearly full and the
 * last one was not in the last half day, or the last three hours when it is almost full).
 */
export function cleanupDue(dataDir, days, nowMs = Date.now(), freeBytes = null) {
  let last = NaN;
  try {
    last = Number(readFileSync(join(dataDir, LAST_RUN_FILE), "utf8").trim());
  } catch {}
  // A time in the future is a changed clock, not a recent run.
  if (!Number.isFinite(last) || last > nowMs) return "first";
  // An hour of slack keeps a check made at the same time each day from slipping to the next day.
  if (nowMs - last >= days * DAY_MS - 60 * 60 * 1000) return "interval";
  const retry = freeBytes !== null && freeBytes < CRITICAL_DISK_BYTES ? CRITICAL_DISK_RETRY_MS : LOW_DISK_RETRY_MS;
  if (freeBytes !== null && freeBytes < LOW_DISK_BYTES && nowMs - last >= retry) return "low-disk";
  return null;
}

/** Records that a scheduled cleanup ran now. */
export function markCleaned(dataDir, nowMs = Date.now()) {
  mkdirSync(dataDir, { recursive: true });
  writeFileSync(join(dataDir, LAST_RUN_FILE), `${nowMs}\n`);
}

/** Copies everything this run prints to `<data>/clean.log`, which is started afresh once it is large. */
function logTo(dataDir) {
  const file = join(dataDir, LOG_FILE);
  try {
    mkdirSync(dataDir, { recursive: true });
    if (existsSync(file) && statSync(file).size > LOG_MAX_BYTES) rmSync(file, { force: true });
  } catch {}
  for (const method of ["log", "warn"]) {
    const print = console[method].bind(console);
    console[method] = (...parts) => {
      print(...parts);
      try {
        appendFileSync(file, `${parts.join(" ")}\n`);
      } catch {}
    };
  }
}

function processList() {
  try {
    if (OS === "win32") {
      return execFileSync(
        "powershell.exe",
        ["-NoProfile", "-NonInteractive", "-Command", "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.Name) $($_.CommandLine)\" }"],
        { encoding: "utf8", timeout: 5000, windowsHide: true },
      ).toLowerCase();
    }
    return execFileSync("ps", ["-A", "-o", "comm=", "-o", "args="], { encoding: "utf8", timeout: 5000 }).toLowerCase();
  } catch {
    return null;
  }
}

const DEPENDENCIES = "idle worktree dependencies (npm ci restores them)";

/** The process table as lower-case text, or null when it could not be read. */
function processTable(source = processList) {
  const text = typeof source === "function" ? source() : source;
  return text === null ? null : text.toLowerCase();
}

function activity(processes = processList()) {
  if (typeof processes === "function") processes = processes();
  // If process inspection fails, preserve anything that might be live.
  if (processes === null) return { buildActive: true, turnActive: true, testActive: true };
  const lines = processes.split(/\r?\n/).filter(Boolean);
  const executable = (line) => line.trim().split(/\s+/, 1)[0].split(/[\\/]/).pop().replace(/\.exe$/i, "");
  const buildActive = lines.some((line) => {
    const exe = executable(line);
    if (/^(cargo|rustc|vite)$/.test(exe)) return true;
    if (/^(bash|sh|zsh)$/.test(exe) && /stage[^\s]*\.sh/i.test(line)) return true;
    if (!/^(node|npm|npx|tauri|vite|tsc)$/.test(exe)) return false;
    if (/(?:[\\/]vite[\\/]bin[\\/]vite\.js|[\\/]\.bin[\\/]vite(?:\.cmd)?)(?=["'\s]|$)/i.test(line)) return true;
    return /tauri(\.exe)?\s+build|stage-(update|ui)(\.mjs|\.sh)?|vite(\.js)?\s+(build|dev)|tsc(\.js)?\s+--noemit/i.test(line);
  });
  const turnActive = lines.some((line) => /^(consilium|codex|claude|agy)$/.test(executable(line)));
  const testActive = lines.some((line) =>
    (/^(node|npm|npx)$/.test(executable(line)) && /(?:^|\s)--test(?:\s|=|$)|check-[^\s]+-ui\.mjs|browser-agent-progress\.mjs/i.test(line)) ||
    (/^(powershell|pwsh)$/.test(executable(line)) && /windows-crash-guardian-smoke\.ps1/i.test(line)),
  );
  return { buildActive, turnActive, testActive };
}

function inspectPath(path, device = null, links = null) {
  let bytes = 0;
  let newestMtimeMs = 0;
  try {
    const st = device === null ? statSync(path) : lstatSync(path);
    // A source cleanup refuses links, mounted filesystems and incomplete scans.
    if (device !== null && (st.dev !== device || (!st.isDirectory() && !st.isFile()))) return null;
    newestMtimeMs = st.mtimeMs;
    if (device !== null && st.isFile() && st.nlink > 1) {
      if (!links) return null;
      const inode = lstatSync(path, { bigint: true }).ino;
      const remaining = links.get(inode) ?? st.nlink;
      links.set(inode, remaining - 1);
      return { bytes: remaining === st.nlink ? st.size : 0, newestMtimeMs };
    }
    if (!st.isDirectory()) return { bytes: st.size, newestMtimeMs };
    if (!links) bytes += st.size;
    const entries = readdirSync(path, { withFileTypes: true });
    for (const entry of entries) {
      const full = join(path, entry.name);
      try {
        if (entry.isDirectory() || device !== null) {
          const child = inspectPath(full, device, links);
          if (!child) return null;
          bytes += child.bytes;
          newestMtimeMs = Math.max(newestMtimeMs, child.newestMtimeMs);
        } else {
          const child = statSync(full);
          bytes += child.size;
          newestMtimeMs = Math.max(newestMtimeMs, child.mtimeMs);
        }
      } catch (error) {
        if (device !== null) throw error;
      }
    }
  } catch (error) {
    if (device !== null) throw error;
  }
  return { bytes, newestMtimeMs };
}

// Cargo creates sibling .lib and .a names for one file. Count it once and
// refuse the profile if any of those names live outside the inspected tree.
function inspectCargoTree(path, device) {
  const links = new Map();
  const result = inspectPath(path, device, links);
  return [...links.values()].every(n => n === 0) ? result : null;
}

function postUpdateOutput(rootDir, relative, git = runGit, inspect = inspectPath) {
  try {
    const root = realpathSync.native(rootDir);
    const path = join(root, relative);
    let entry;
    try {
      entry = lstatSync(path);
    } catch (error) {
      if (error.code === "ENOENT") return { state: "missing" };
      throw error;
    }
    if (!entry.isDirectory()) return { state: "protected" };
    const actual = realpathSync.native(path);
    if (OS === "win32" ? actual.toLowerCase() !== path.toLowerCase() : actual !== path) return { state: "protected" };
    // Ignore rules establish that this path is intended to be generated output.
    // Check the index as well so force-added files or nested tracked paths still win.
    try {
      git(root, ["check-ignore", "--quiet", "--", relative]);
    } catch (error) {
      if (error.status === 1) return { state: "protected" };
      throw error;
    }
    const trackedPath = `:(${OS === "win32" ? "icase," : ""}literal)${relative}`;
    if (git(root, ["ls-files", "-z", "--", trackedPath])) return { state: "protected" };
    const info = inspect(path, statSync(root).dev);
    return info ? { state: "output", path, ...info } : { state: "protected" };
  } catch {
    return { state: "retry" };
  }
}

/**
 * The `node_modules` folder of an idle worktree when `npm ci` can make it again and nothing else
 * needs it, or null. Worktrees often link to one shared install, so a folder another worktree
 * links to stays. `processes` is the process table: a program started from the folder keeps it.
 */
export function idleDependencies(wt, inspected, { git = runGit, nowMs = Date.now(), processes = "" } = {}) {
  if (["main", "missing", "unknown"].includes(wt.state) || wt.locked || processes === null) return null;
  try {
    const path = join(wt.path, "node_modules");
    const entry = lstatSync(path);
    if (!entry.isDirectory() || !existsSync(join(wt.path, "package-lock.json"))) return null;
    if (nowMs - Math.max(entry.mtimeMs, worktreeLastWorkedMs(wt.path, git)) < DEPENDENCIES_MIN_IDLE_MS) return null;
    if (isInside(process.cwd(), wt.path) || processes.includes(wt.path.toLowerCase())) return null;
    git(wt.path, ["check-ignore", "--quiet", "--", "node_modules"]);
    if (git(wt.path, ["ls-files", "-z", "--", "node_modules"])) return null;
    // Checkouts of other repositories beside this one may link to it as well.
    const beside = readdirSync(dirname(wt.path)).map((name) => join(dirname(wt.path), name));
    for (const other of new Set([...inspected.map((item) => item.path), ...beside])) {
      if (other === wt.path) continue;
      const link = join(other, "node_modules");
      if (existsSync(link) && isInside(link, path)) return null;
    }
    return path;
  } catch {
    return null;
  }
}

function observedVersion(dataDir, file) {
  try {
    const version = readFileSync(join(dataDir, file), "utf8").trim();
    return /^\d+\.\d+\.\d+(?:[-+][0-9a-z.+-]+)?$/i.test(version) ? version : null;
  } catch {
    return null;
  }
}

function recordCleanedVersion(dataDir, version) {
  const stamp = join(dataDir, CLEANED_VERSION_FILE);
  const temp = `${stamp}.${process.pid}-${randomUUID().replace(/-/g, "")}.tmp`;
  try {
    writeFileSync(temp, `${version}\n`, { flag: "wx" });
    renameSync(temp, stamp);
  } finally {
    rmSync(temp, { force: true });
  }
}

/** Existing schedules check the running app version without changing their regular cadence. */
export function runScheduledPostUpdate(dataDir, opts = {}) {
  const noTransition = { result: null, skipCheckoutOutputs: false };
  const version = observedVersion(dataDir, "last-version.txt");
  const before = observedVersion(dataDir, CLEANED_VERSION_FILE);
  if (!version || before === version) return noTransition;
  if (!before) {
    if (!opts.dryRun) recordCleanedVersion(dataDir, version);
    return noTransition;
  }
  const { buildActive, testActive } = activity(opts.customProcessList);
  if ((opts.buildActive ?? buildActive) || testActive) return { result: null, skipCheckoutOutputs: true };

  opts.onCleanup?.(version);
  let scanDeferred = false;
  const result = runClean({ ...opts, customDataDir: dataDir, postUpdate: true, onBuildBusy: () => { scanDeferred = true; } });
  const rootDir = opts.customRootDir || ROOT;
  // Unreadable output is unresolved, whereas a known tracked or linked path is protected.
  // Keep the old version when fresh output, failed removal or inspection still needs a retry.
  const deferredBuild = result.targets.some(item => item.cargo && !result.removed.includes(item));
  if (!opts.dryRun && !scanDeferred && !deferredBuild && !POST_UPDATE_OUTPUTS.some(([relative]) => {
    const { state } = postUpdateOutput(rootDir, relative, opts.git);
    return state === "output" || state === "retry";
  })) {
    try {
      recordCleanedVersion(dataDir, version);
    } catch (error) {
      // Cleanup itself may already have reclaimed space. Keep its result for reporting.
      opts.onCleanupError?.();
      console.warn(`Could not record the post-update cleanup check: ${error.message}`);
    }
  }
  // The regular scheduled pass may still be due on this invocation. It must
  // not apply its manual cleanup rules to paths inspected by the post-update pass.
  return { result, skipCheckoutOutputs: true };
}

function formatBytes(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function findCleanableTargets(opts = {}) {
  const {
    all = false,
    postUpdate = false,
    skipCheckoutOutputs = false,
    scheduled = false,
    target = false,
    repos = false,
    longRun = false,
    worktrees = longRun,
    data = longRun,
    force = false,
    minAgeMs = DEFAULT_MIN_AGE_MS,
    customTmpDirs = null,
    customDataDir = null,
    customRootDir = null,
    nowMs = Date.now(),
  } = opts;

  const rootDir = customRootDir || ROOT;
  const dataDir = customDataDir || DATA;
  const targets = [];
  // Configured Cargo roots, registered worktrees and marked temp folders
  // must never bypass the ownership and inactivity checks for chat work.
  const managed = join(dataDir, "chat-workspaces");
  const outsideChats = item => item.chatWorkspace || (!isInside(item.path, managed) && !isInside(managed, item.path));
  const detected = activity(opts.customProcessList);
  const buildActive = opts.buildActive ?? (detected.buildActive || detected.testActive);
  let processes;
  const processText = () => (processes === undefined ? (processes = processTable(opts.customProcessList)) : processes);
  const turnActive = opts.turnActive ?? detected.turnActive;
  if (postUpdate && (buildActive || detected.testActive)) opts.onBuildBusy?.();

  const addGuardedCheckoutOutput = (relative, category) => {
    if (buildActive || detected.testActive) return;
    const item = postUpdateOutput(rootDir, relative, opts.git);
    if (item.state === "output" && nowMs - item.newestMtimeMs >= DEFAULT_MIN_AGE_MS) {
      targets.push({ path: item.path, bytes: item.bytes, category, postUpdateOutput: relative });
    }
  };

  const scanned = new Set();
  const addCargoProfiles = (targetDir) => {
    if (buildActive || detected.testActive) return;
    const key = OS === "win32" ? targetDir.toLowerCase() : targetDir;
    if (scanned.has(key)) return;
    scanned.add(key);
    // Explicitly configuring a checkout must never bypass the Git checks.
    const checkout = basename(targetDir).toLowerCase() === "target" &&
      basename(dirname(targetDir)).toLowerCase() === "src-tauri" ? dirname(dirname(targetDir)) : null;
    for (const profile of ["debug", "release"]) {
      const output = inspectBuild(targetDir, profile, inspectCargoTree, nowMs);
      if (!output) continue;
      if (checkout && postUpdateOutput(checkout, "src-tauri/target/" + profile, opts.git, inspectCargoTree).state !== "output") continue;
      targets.push({ ...output, checkout });
    }
  };
  if ((postUpdate || scheduled) && !skipCheckoutOutputs && !buildActive && !detected.testActive) {
    addCargoProfiles(join(rootDir, "src-tauri", "target"));
    for (const path of configuredTargets(dataDir)) addCargoProfiles(path);
  }

  if (postUpdate) {
    for (const [relative, category] of POST_UPDATE_OUTPUTS) {
      addGuardedCheckoutOutput(relative, category);
    }
    return targets.filter(outsideChats);
  }

  const add = (path, category, { aged = false, buildSensitive = false, turnSensitive = false, minAge = minAgeMs, extra = {} } = {}) => {
    if (buildSensitive && buildActive) return;
    if (turnSensitive && turnActive) return;
    const info = inspectPath(path);
    if (aged && !force && minAge > 0 && nowMs - info.newestMtimeMs < minAge) return;
    targets.push({ path, category, bytes: info.bytes, ...extra });
  };

  // 1. Temporary directories (system tmpdir and /tmp on Unix).
  const tmpDirs = customTmpDirs || (OS === "win32" ? [tmpdir()] : Array.from(new Set([tmpdir(), "/tmp"])));
  for (const dir of tmpDirs) {
    if (buildActive || turnActive) break;
    try {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        if (!entry.isDirectory() || !entry.name.startsWith("consilium-")) continue;
        const item = temporaryArtifact(join(dir, entry.name), opts);
        if (item) targets.push(item);
      }
    } catch {}
  }

  // 2. Data directory leftovers (staged update temp folders, stale agent-slot locks, repo caches).
  if (existsSync(dataDir)) {
    // update/*.tmp
    const updateDir = join(dataDir, "update");
    if (existsSync(updateDir)) {
      try {
        for (const name of readdirSync(updateDir)) {
          if (name.endsWith(".tmp")) {
            const full = join(updateDir, name);
            add(full, "interrupted update", { aged: true, buildSensitive: true });
          }
        }
      } catch {}
    }

    // Never clean agent-slots here. Their numeric names are capacity slot IDs,
    // not PIDs, and the engine already recovers abandoned file locks safely.

    if (data) {
      if (!buildActive && !detected.buildActive && !detected.testActive) {
        for (const item of chatWorkspaces(dataDir, nowMs)) {
          if (item.chatWorkspace.action === "remove") targets.push(item);
          else opts.onWorkspaceReview?.(item);
        }
      }
      // Session-safety snapshots: the newest few always stay, older ones go after a week.
      const safetyDir = join(dataDir, "safety");
      if (existsSync(safetyDir)) {
        try {
          const sessions = readdirSync(safetyDir)
            .map((name) => ({ name, at: Number(/^session-(\d+)$/.exec(name)?.[1] ?? NaN) }))
            .filter((s) => Number.isFinite(s.at))
            .sort((a, b) => b.at - a.at);
          for (const session of sessions.slice(SAFETY_KEEP_NEWEST)) {
            add(join(safetyDir, session.name), "old session-safety snapshot", { aged: true, minAge: SAFETY_MAX_AGE_MS });
          }
        } catch {}
      }

      // Files left by a save that was interrupted. Conversations, task boards and receipts are never touched.
      for (const dir of [dataDir, join(dataDir, "conversations")]) {
        if (!existsSync(dir)) continue;
        try {
          for (const entry of readdirSync(dir, { withFileTypes: true })) {
            if (entry.isFile() && ATOMIC_TMP.test(entry.name)) add(join(dir, entry.name), "interrupted save", { aged: true });
          }
        } catch {}
      }
    }

    // Cached ingested repositories (cleaned when --all or --repos is requested)
    if (all || repos) {
      const reposDir = join(dataDir, "repos");
      if (existsSync(reposDir)) {
        try {
          for (const name of readdirSync(reposDir)) {
            const full = join(reposDir, name);
            add(full, "cached ingested repo", { aged: true, turnSensitive: true });
          }
        } catch {}
      }
    }
  }

  // 3. Project repository artifacts.
  if (!skipCheckoutOutputs) {
    if (scheduled) {
      addGuardedCheckoutOutput("dist", "frontend build (dist/)");
      addGuardedCheckoutOutput("node_modules/.vite", "vite cache");
    } else {
      const distDir = join(rootDir, "dist");
      if (existsSync(distDir)) {
        add(distDir, "frontend build (dist/)", { buildSensitive: true });
      }

      const viteCache = join(rootDir, "node_modules", ".vite");
      if (existsSync(viteCache)) {
        add(viteCache, "vite cache", { buildSensitive: true });
      }
    }
  }

  // Cargo target directory (cleaned when --all or --target is specified).
  if (all || target) {
    const targetDir = join(rootDir, "src-tauri", "target");
    if (existsSync(targetDir)) {
      add(targetDir, "Rust build cache (target/)", { buildSensitive: true });
    }
  }

  // 4. Agent worktrees whose work is on the default branch, and build caches in idle worktrees.
  if (worktrees) {
    const inspected = opts.customWorktrees ?? inspectWorktrees(rootDir, { git: opts.git, nowMs, force, base: opts.base });
    for (const wt of inspected) {
      // While an AI works, finished worktrees stay, but on a low disk their dependencies need not.
      if (wt.removable && !(opts.lowDisk && turnActive)) {
        const kept = wt.branch ? `branch ${wt.branch} kept` : "no branch: it was on a detached commit";
        // A clean, merged checkout can still be another agent's working directory. Git's
        // timestamps do not record reads, and git worktree remove does not detect running
        // processes, so keep source checkouts while a turn or build may be using them.
        add(wt.path, `finished worktree (${wt.reason}; ${kept})`, {
          buildSensitive: true,
          turnSensitive: true,
          extra: { worktreeOf: rootDir },
        });
        continue;
      }
      if (wt.state === "main" || wt.state === "missing") continue;
      // Finished in every other way, so say why it is still there.
      if (wt.state === "ignored") console.log(`Kept: ${wt.path} (${wt.reason})`);
      // A worktree that stays keeps its source, but a day-old Rust build cache is only disk space.
      const cache = join(wt.path, "src-tauri", "target");
      if (opts.lowDisk && !buildActive) {
        const path = idleDependencies(wt, inspected, { git: opts.git, nowMs, processes: processText() });
        if (path) add(path, DEPENDENCIES, { buildSensitive: true, extra: { dependenciesOf: wt, inspected } });
      }
      if (scheduled) addCargoProfiles(cache);
      else if (existsSync(cache)) add(cache, "idle worktree build cache", { aged: true, minAge: WORKTREE_MIN_IDLE_MS, buildSensitive: true });
    }
  }

  return targets.filter(outsideChats);
}

function conversationLines(file) {
  // Counts newlines without loading the log: a long one is tens of megabytes.
  let lines = 0;
  const fd = openSync(file, "r");
  try {
    const chunk = Buffer.allocUnsafe(1 << 16);
    for (let read = readSync(fd, chunk, 0, chunk.length, null); read > 0; read = readSync(fd, chunk, 0, chunk.length, null)) {
      for (let i = 0; i < read; i++) if (chunk[i] === 10) lines++;
    }
  } finally {
    closeSync(fd);
  }
  return lines;
}

/** What a long-running council has built up, without deleting anything. Returns the report's lines. */
export function healthReport(opts = {}) {
  const rootDir = opts.customRootDir || ROOT;
  const dataDir = opts.customDataDir || DATA;
  const lines = [];
  const warnings = [];

  try {
    const fs = (opts.statfs || statfsSync)(existsSync(dataDir) ? dataDir : homedir());
    const free = Number(fs.bavail) * Number(fs.bsize);
    const total = Number(fs.blocks) * Number(fs.bsize);
    lines.push(`Disk: ${formatBytes(free)} free of ${formatBytes(total)}`);
    if (free < LOW_DISK_BYTES) warnings.push(`Only ${formatBytes(free)} of disk space is free. Below ${formatBytes(LOW_DISK_BYTES)} the whole computer slows down; run \`npm run clean:long-run\`.`);
  } catch {}

  const conversations = join(dataDir, "conversations");
  if (existsSync(conversations)) {
    const logs = [];
    try {
      for (const name of readdirSync(conversations)) {
        if (!name.endsWith(".jsonl")) continue;
        const file = join(conversations, name);
        logs.push({ id: name.slice(0, -".jsonl".length), file, bytes: statSync(file).size });
      }
    } catch {}
    logs.sort((a, b) => b.bytes - a.bytes);
    lines.push(`Conversations: ${logs.length}, ${formatBytes(logs.reduce((sum, log) => sum + log.bytes, 0))} of logs`);
    for (const log of logs.filter((l) => l.bytes >= LONG_CONVERSATION_BYTES)) {
      let entries = 0;
      try {
        entries = conversationLines(log.file);
      } catch {}
      warnings.push(`Conversation ${log.id} is ${formatBytes(log.bytes)} (${entries} entries). It still works, but every AI turn reads it: start a new conversation for new work.`);
    }
  }

  let inspected = [];
  try {
    inspected = opts.customWorktrees ?? inspectWorktrees(rootDir, { git: opts.git, nowMs: opts.nowMs, base: opts.base });
  } catch {}
  const others = inspected.filter((wt) => wt.state !== "main");
  if (others.length) {
    const count = (state) => others.filter((wt) => wt.state === state).length;
    const removable = others.filter((wt) => wt.removable).length;
    lines.push(`Worktrees: ${others.length} (${removable} finished and removable, ${count("dirty")} with uncommitted files, ${count("ignored")} with ignored files to keep, ${count("unmerged")} with commits not on ${others[0].base ?? "the default branch"})`);
    if (removable >= 10) warnings.push(`${removable} finished worktrees can be removed with \`npm run clean:long-run\` (their branches are kept).`);
    let cacheBytes = 0;
    for (const wt of others) {
      const cache = join(wt.path, "src-tauri", "target");
      if (existsSync(cache)) cacheBytes += inspectPath(cache).bytes;
    }
    if (cacheBytes) lines.push(`Worktree build caches: ${formatBytes(cacheBytes)}`);
  }

  if (existsSync(dataDir)) lines.push(`App data: ${formatBytes(inspectPath(dataDir).bytes)} in ${dataDir}`);
  return { lines, warnings };
}

/** The conversation that was used last, where a notice reaches the council: its id, or null. */
export function newestConversation(dataDir) {
  let newest = null;
  try {
    const dir = join(dataDir, "conversations");
    for (const name of readdirSync(dir)) {
      if (!/^[0-9a-f-]{36}\.json$/.test(name)) continue;
      try {
        const meta = JSON.parse(readFileSync(join(dir, name), "utf8"));
        const updated = Number(meta.updated) || 0;
        if (typeof meta.id === "string" && (!newest || updated > newest.updated)) newest = { id: meta.id, updated };
      } catch {}
    }
  } catch {}
  return newest?.id ?? null;
}

/**
 * The chat notice for one cleanup, or null when the run is not worth telling the council about.
 * One paragraph of plain text: no command boxes, TASK or REQUEST lines, so nothing in it runs
 * or changes the task board.
 */
export function cleanupNote({ reason, computer, result, freeBefore, freeAfter, warnings = [], repeat = false }) {
  // The council was already told the disk is low; say it again only when something was freed.
  if (repeat && !result.count) return null;
  const worktrees = result.removed.filter((item) => item.worktreeOf).length;
  const caches = result.removed.filter((item) => /build cache/.test(item.category)).length;
  const checkoutOutputs = result.removed.filter((item) => item.postUpdateOutput).length;
  const chats = result.removed.filter((item) => item.chatWorkspace).length;
  if (reason !== "low-disk" && worktrees === 0 && chats === 0 && result.totalBytes < NOTIFY_MIN_BYTES) return null;
  const why = reason === "low-disk" && freeBefore !== null
    ? `free disk space was down to ${formatBytes(freeBefore)}`
    : reason === "post-update" ? "Consilium was updated" : "the scheduled upkeep was due";
  const parts = [];
  if (worktrees) parts.push(`${worktrees} finished worktree(s), branches kept`);
  if (caches) parts.push(`${caches} idle build cache(s)`);
  if (checkoutOutputs) parts.push(`${checkoutOutputs} idle generated output(s)`);
  if (chats) parts.push(`${chats} idle chat workspace(s)`);
  const dependencies = result.removed.filter((item) => item.dependenciesOf).length;
  if (dependencies) parts.push(`${dependencies} idle worktree dependency folder(s), which 'npm ci' restores`);
  const other = result.count - worktrees - caches - checkoutOutputs - chats - dependencies;
  if (other > 0) parts.push(`${other} old snapshot(s) and temporary item(s)`);
  const did = result.count
    ? `Removed ${parts.join(", ")} and freed ${formatBytes(result.totalBytes)}.`
    : "Nothing could be removed safely.";
  const now = freeAfter !== null ? ` ${formatBytes(freeAfter)} is free now.` : "";
  const still = warnings.length ? ` Still needs attention: ${warnings.map((w) => w.replace(/`/g, "'")).join(" ")}` : "";
  return `[Consilium cleanup on ${computer} | automatic] Ran because ${why}. ${did}${now} Conversations and task boards were not touched; worktrees with uncommitted files or unmerged commits were left alone.${still}`;
}

function notificationCommands(os = OS, env = process.env) {
  if (os === "darwin") return ["consilium", "/Applications/Consilium.app/Contents/MacOS/consilium"];
  if (os !== "win32") return ["consilium"];

  // install-cli puts a .cmd shim on PATH. Task Scheduler may lack that PATH, and
  // execFileSync cannot run the shim directly. Keep the notice out of a shell.
  const commands = [];
  if (env.LOCALAPPDATA && win32.isAbsolute(env.LOCALAPPDATA)) {
    commands.push(win32.join(env.LOCALAPPDATA, "Consilium", "consilium.exe"));
    commands.push(win32.join(env.LOCALAPPDATA, "Programs", "Consilium", "consilium.exe"));
  }
  if (env.ProgramFiles && win32.isAbsolute(env.ProgramFiles)) {
    commands.push(win32.join(env.ProgramFiles, "Consilium", "consilium.exe"));
  }
  return [...commands, "consilium"];
}

/** Posts `text` in the conversation with the `consilium` command, which also sends it to linked computers. */
export function postNote(dataDir, text, opts = {}) {
  const conversation = opts.conversation ?? newestConversation(dataDir);
  if (!conversation) return "there is no conversation to post in";
  const commands = opts.commands ?? notificationCommands(opts.platform, opts.env);
  for (const command of commands) {
    try {
      (opts.exec || execFileSync)(command, ["say", "-c", conversation, text], { stdio: ["ignore", "pipe", "pipe"], timeout: 60_000, windowsHide: true });
      return null;
    } catch (err) {
      // A command that started may already have delivered the notice. Never send it twice.
      if (err.code !== "ENOENT") return String(err.stderr || "").trim().split(/\r?\n/)[0] || err.code || "consilium failed";
    }
  }
  return "the consilium command was not found";
}

export function runClean(opts = {}) {
  const { dryRun = false } = opts;
  const reviews = [];
  const targets = findCleanableTargets({ ...opts, onWorkspaceReview: item => reviews.push(item) });
  const applyWorkspace = item => applyChatWorkspace(opts.customDataDir || DATA, item, opts.nowMs ?? Date.now(), () => {
    const { buildActive, testActive } = activity(opts.customProcessList);
    return buildActive || testActive;
  });
  for (const item of reviews) {
    const { action } = item.chatWorkspace;
    if (dryRun) {
      const note = action === "mark" ? "Would mark for another check after 24 hours" :
        action === "wait" ? "Still inside the 24-hour waiting period" : "Would clear eligibility";
      console.log(`[dry-run] ${note}: ${item.path}`);
    } else if (action !== "wait") {
      try { applyWorkspace(item); }
      catch (err) {
        opts.onCleanupError?.();
        console.warn(`Kept chat workspace ${item.path}: ${err.message}`);
      }
    }
  }
  const cleanableBytes = targets.reduce((sum, item) => sum + item.bytes, 0);
  let reclaimedBytes = 0;
  let cleanedCount = 0;
  let prune = null;
  const removed = [];

  for (const item of targets) {
    if (dryRun) {
      console.log(`[dry-run] Would remove: ${item.path} (${item.category}, ${formatBytes(item.bytes)})`);
    } else {
      try {
        if (item.chatWorkspace) {
          if (!applyWorkspace(item)) continue;
        } else if (item.worktreeOf) {
          // Through git, never by deleting the folder: git refuses when a file would be lost.
          (opts.removeWorktree || removeWorktree)(item.worktreeOf, item.path, opts.git || runGit);
          prune = item.worktreeOf;
        } else {
          if (item.cargo) {
            const { target, profile } = item.cargo;
            const current = inspectBuild(target, profile, inspectCargoTree, opts.nowMs ?? Date.now());
            if (!current || current.path !== item.path || current.bytes !== item.bytes) continue;
            if (item.checkout && postUpdateOutput(item.checkout, "src-tauri/target/" + profile, opts.git, inspectCargoTree).state !== "output") continue;
            const { buildActive, testActive } = activity(opts.customProcessList);
            if (buildActive || testActive) continue;
          }
          if (item.dependenciesOf) {
            // Removing the ones before it can take minutes, so look again at each.
            const processes = processTable(opts.customProcessList);
            const { buildActive, testActive } = activity(processes);
            if ((opts.buildActive ?? buildActive) || testActive) continue;
            if (!idleDependencies(item.dependenciesOf, item.inspected, { git: opts.git, nowMs: opts.nowMs, processes })) continue;
          }
          if (item.postUpdateOutput) {
            const current = postUpdateOutput(opts.customRootDir || ROOT, item.postUpdateOutput, opts.git);
            if (current.state !== "output" || current.path !== item.path || (opts.nowMs ?? Date.now()) - current.newestMtimeMs < DEFAULT_MIN_AGE_MS) continue;
            const { buildActive, testActive } = activity(opts.customProcessList);
            if ((opts.buildActive ?? buildActive) || testActive) continue;
          }
          if (item.tempIdentity) {
            const active = activity(opts.customProcessList);
            if ((opts.buildActive ?? (active.buildActive || active.testActive)) || (opts.turnActive ?? active.turnActive)) continue;
            if (!temporaryArtifact(item.path, opts, item)) continue;
          }
          (opts.remove || rmSync)(item.path, { recursive: true, force: true });
        }
        if (existsSync(item.path)) throw new Error("path still exists after removal");
        cleanedCount++;
        reclaimedBytes += item.bytes;
        removed.push(item);
        opts.onRemoved?.(item.bytes);
        console.log(`Removed: ${item.path} (${item.category}, ${formatBytes(item.bytes)})`);
      } catch (err) {
        opts.onCleanupError?.();
        console.warn(`Could not remove ${item.path}: ${err.message}`);
      }
    }
  }

  if (dryRun) {
    console.log(`[dry-run] Total cleanable: ${targets.length} items, ${formatBytes(cleanableBytes)}.`);
    return { count: targets.length, totalBytes: cleanableBytes, targets, removed };
  }
  if (prune && !pruneWorktrees(prune, opts.git || runGit)) opts.onCleanupError?.();
  console.log(`Clean complete: ${cleanedCount} items, reclaimed ${formatBytes(reclaimedBytes)}.`);
  return { count: cleanedCount, totalBytes: reclaimedBytes, targets, removed };
}

/** The transition cleanup and regular upkeep may both run during the same schedule check. */
export function combineCleanupResults(transition, regular) {
  if (!transition) return regular;
  if (!regular) return transition;
  return {
    count: transition.count + regular.count,
    totalBytes: transition.totalBytes + regular.totalBytes,
    targets: [...transition.targets, ...regular.targets],
    removed: [...transition.removed, ...regular.removed],
  };
}

// A single local snapshot for the app, independent of the optional Council chat summary.
// Never publish paths, process output or error messages. A full disk must not prevent cleanup.
function writeCleanupStatus(dataDir, status) {
  const file = join(dataDir, "cleanup-status.json");
  let temp;
  try {
    mkdirSync(dataDir, { recursive: true });
    const path = `${file}.${process.pid}-${randomUUID().replace(/-/g, "")}.tmp`;
    const fd = openSync(path, "wx", 0o600);
    temp = path;
    try {
      writeFileSync(fd, JSON.stringify(status) + "\n");
    } finally {
      closeSync(fd);
    }
    renameSync(temp, file);
  } catch {
    if (temp) {
      try { rmSync(temp, { force: true }); } catch {}
    }
  }
}

const byteCount = value => Number.isSafeInteger(value) && value >= 0 ? value : null;

function diskDrive(dir) {
  if (OS !== "win32") return null;
  try {
    return realpathSync.native(dir).match(/^[a-z]:/i)?.[0].toUpperCase() ?? null;
  } catch {
    return null;
  }
}

/** Run one CLI request. The scheduled transition and regular pass share one notification. */
export function runCleanup(opts = {}) {
  const { days, longRun, dryRun, postUpdate } = opts;
  const dataDir = opts.customDataDir || DATA;
  const scheduled = days !== undefined;
  // Measure the same volume before and after, including when the profile has yet to be created.
  const disk = existsSync(dataDir) ? dataDir : homedir();
  const freeBefore = byteCount(freeDiskBytes(disk, opts.statfs));
  const reason = scheduled ? cleanupDue(dataDir, days, Date.now(), freeBefore) : postUpdate ? "post-update" : "requested";
  const lowDisk = Boolean(longRun) && freeBefore !== null && freeBefore < LOW_DISK_BYTES;
  // A low-disk run that the ordinary half-day wait would have held back.
  const repeat = reason === "low-disk" && cleanupDue(dataDir, days, Date.now(), CRITICAL_DISK_BYTES) === null;
  let running = null;
  let failed = false;
  let removedCount = 0;
  let reclaimedBytes = 0;
  let freeAfter = null;
  const pass = {
    ...opts,
    onCleanupError() { failed = true; },
    onRemoved(bytes) { removedCount++; reclaimedBytes += bytes; },
  };
  function start() {
    if (dryRun || running) return;
    running = {
      version: 1, runId: randomUUID(), state: "running", reason: reason ?? "post-update",
      startedAt: Date.now(), finishedAt: null, freeBefore, freeAfter: null,
      reclaimedBytes: null, removedCount: null, drive: diskDrive(disk),
    };
    writeCleanupStatus(dataDir, running);
    if (scheduled) opts.startLog?.(dataDir);
  }

  let skipCheckoutOutputs = false;
  let postUpdateRun = null;
  let result;
  try {
    if (scheduled && longRun) {
      try {
        const transition = runScheduledPostUpdate(dataDir, {
          ...pass,
          onCleanup(version) {
            start();
            console.log(`Consilium post-update cleanup for ${version}`);
          },
        });
        postUpdateRun = transition.result;
        skipCheckoutOutputs = transition.skipCheckoutOutputs;
      } catch (error) {
        if (running) failed = true;
        skipCheckoutOutputs = true;
        console.warn(`Could not record the post-update cleanup check: ${error.message}`);
      }
    }
    if (!reason && !postUpdateRun) {
      if (!running) console.log(`The last scheduled cleanup was less than ${days} day(s) ago and the disk has room; nothing to do.`);
      return null;
    }
    if (reason) {
      start();
      if (scheduled) console.log(`Consilium scheduled cleanup, ${new Date().toISOString()} (${reason})`);
    }
    const regularRun = reason ? runClean({ ...pass, scheduled, skipCheckoutOutputs, lowDisk }) : null;
    result = combineCleanupResults(postUpdateRun, regularRun);
    if (scheduled && reason && !dryRun) markCleaned(dataDir);
  } catch (error) {
    failed = true;
    throw error;
  } finally {
    if (running) {
      freeAfter = byteCount(freeDiskBytes(disk, opts.statfs));
      writeCleanupStatus(dataDir, {
        ...running, state: failed ? "failed" : "finished", finishedAt: Math.max(running.startedAt, Date.now()),
        freeAfter, reclaimedBytes: byteCount(reclaimedBytes), removedCount,
      });
    }
  }
  return { reason: reason ?? "post-update", result, freeBefore, freeAfter, repeat };
}

// announce_update rewrites this file on every desktop start, even within the same
// version. Watch one file, including its first creation after a fresh install.
// No repository code is launched by the GUI. Run this helper from a trusted copy.
export function watchAppStarts(run, { dataDir = DATA, interval = 2000 } = {}) {
  const file = join(dataDir, "last-version.txt");
  let last;
  try { last = lstatSync(file, { bigint: true }).mtimeNs; } catch { /* First launch. */ }
  function onChange() {
    try {
      const info = lstatSync(file, { bigint: true });
      if (!info.isFile() || info.nlink !== 1n || info.size > 80n || info.mtimeNs === last) return;
      // A truncate/write sequence may briefly leave an empty marker.
      if (!observedVersion(dataDir, "last-version.txt")) return;
      last = info.mtimeNs;
      run();
    } catch (error) {
      if (error.code !== "ENOENT") console.warn("Startup cleanup skipped", error.message);
    }
  }
  watchFile(file, { interval, bigint: true }, onChange);
  return () => unwatchFile(file, onChange);
}

function main(argv) {
  const args = new Set(argv);
  if (args.has("--help") || args.has("-h")) {
    console.log(`Usage: node scripts/clean.mjs [options]

Options:
  --dry-run   Show items and estimated reclaimed bytes without deleting
  --all       Deep clean: temp artifacts, dist/, cached repos, and src-tauri/target
  --target    Clean src-tauri/target Rust build directory
  --repos     Clean cached shallow repo clones in Consilium data folder
  --worktrees Remove finished agent worktrees and idle worktree build caches
  --data      App-data upkeep: old snapshots, interrupted saves and verified
              chat workspaces idle for a week. Nonempty work needs a second
              check at least a day later. --dry-run never marks or removes it.
  --long-run  Safe clean plus --worktrees and --data, for councils that run for days.
              Below 15 GB free it also removes node_modules from worktrees idle for
              three days, unless another worktree links to it
  --post-update  Remove ignored build/test output idle for an hour and Cargo
                 profiles idle for a day (only combine with --dry-run)
  --watch-start  Watch for desktop starts and run the post-update checks on each
                 start. Keep this process running. Only combine with --dry-run.
  --report    Health report (disk, long conversations, worktrees); deletes nothing
  --if-due N  Run only when the last --if-due run was N or more days ago, or sooner when
              the disk is nearly full, and log to clean.log in the Consilium data folder
              (used by npm run clean:schedule)
  --notify    After a run that removed worktrees, freed real space or was caused by a
              full disk, post a summary in the newest conversation; linked computers get it too
  --force     Ignore the age checks (active work is still preserved)
  -h, --help  Show this help message

Active AI turns, builds, staged updates, and agent capacity locks are always
preserved. If the process table cannot be read, cleanup fails safe.

A worktree is removed only when it has no uncommitted or untracked files, no
ignored ones that a build would not make again (such as .env), all of its
commits are on the default branch, and it was not used for a day. Its branch
is kept. Conversations and task boards are never touched.
`);
    process.exit(0);
  }

  const dryRun = args.has("--dry-run");
  if (args.has("--watch-start")) {
    if (argv.some((arg) => arg !== "--watch-start" && arg !== "--dry-run")) {
      console.error("--watch-start only accepts --dry-run");
      process.exit(2);
    }
    return watchAppStarts(() => runClean({ dryRun, postUpdate: true }));
  }
  if (args.has("--post-update")) {
    if (argv.some((arg) => arg !== "--post-update" && arg !== "--dry-run")) {
      console.error("--post-update only accepts --dry-run");
      process.exit(2);
    }
    runCleanup({ dryRun, postUpdate: true });
    process.exit(0);
  }
  const all = args.has("--all");
  const target = args.has("--target");
  const repos = args.has("--repos");
  const force = args.has("--force");
  const longRun = args.has("--long-run");
  const worktrees = longRun || args.has("--worktrees");
  const data = longRun || args.has("--data");

  if (args.has("--report")) {
    const { lines, warnings } = healthReport();
    for (const line of lines) console.log(line);
    for (const warning of warnings) console.log(`! ${warning}`);
    if (!warnings.length) console.log("Nothing needs attention.");
    process.exit(0);
  }

  const dueAt = argv.indexOf("--if-due");
  const days = dueAt >= 0 ? Number(argv[dueAt + 1]) : undefined;
  if (dueAt >= 0) {
    if (!Number.isInteger(days) || days < 1 || days > 30) {
      console.error("--if-due takes a whole number of days from 1 to 30");
      process.exit(2);
    }
  }

  const outcome = runCleanup({ dryRun, all, target, repos, longRun, worktrees, data, force, days, startLog: logTo });
  if (outcome && args.has("--notify") && !dryRun) {
    const note = { ...outcome, computer: hostname().replace(/\.local$/, "") };
    // The health report walks every worktree again, so it is made only for a run worth reporting.
    const text = cleanupNote(note) && cleanupNote({ ...note, warnings: healthReport().warnings });
    if (text) {
      const failure = postNote(DATA, text);
      console.log(failure ? `Could not post the summary in the chat: ${failure}` : "Posted a summary in the newest conversation.");
    }
  }
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  main(process.argv.slice(2));
}
