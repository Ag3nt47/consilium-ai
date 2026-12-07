#!/usr/bin/env node
// Cleans up temporary files, build workspaces, staging logs, and leftover artifacts
// so the host computer does not get bogged down or run out of disk space.
//
// Usage:
//   node scripts/clean.mjs            Safe clean: idle temp workspaces, logs, test artifacts, dist/
//   node scripts/clean.mjs --all      Deep clean: includes src-tauri/target build cache and cached repos
//   node scripts/clean.mjs --target   Cleans src-tauri/target Rust build cache
//   node scripts/clean.mjs --repos    Cleans cached GitHub repo shallow clones
//   node scripts/clean.mjs --worktrees  Finished agent worktrees (branches kept) and idle worktree build caches
//   node scripts/clean.mjs --data     App-data upkeep: old session-safety snapshots and stray temporary files
//   node scripts/clean.mjs --long-run Everything a council needs to keep running for days: safe clean, --worktrees, --data
//   node scripts/clean.mjs --report   Health report: free disk, long conversations, worktrees; deletes nothing
//   node scripts/clean.mjs --force    Ignore minimum age; live turns and builds remain protected
//   node scripts/clean.mjs --dry-run  Lists files and bytes to clean without deleting

import { execFileSync } from "node:child_process";
import { closeSync, existsSync, openSync, readdirSync, readSync, rmSync, statfsSync, statSync } from "node:fs";
import { homedir, platform, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { WORKTREE_MIN_IDLE_MS, inspectWorktrees, pruneWorktrees, removeWorktree, runGit } from "./clean-worktrees.mjs";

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

// Patterns in temporary directories that belong to Consilium builds, tests, and stages.
const TEMP_FILE_PATTERNS = [
  /^c0\d+/, // e.g. /tmp/c0311, /tmp/c0310 staging workspaces
  /^stage.*\.log$/,
  /^stage.*\.sh$/,
  /^stage-ui-.*\.log$/,
  /^stage-ui-.*\.sh$/,
  /^consilium-/,
  /^reaper-\d+/,
];

// A full hour avoids mistaking a slow AI turn or release link for abandoned work.
const DEFAULT_MIN_AGE_MS = 60 * 60 * 1000;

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

function activity(processes = processList()) {
  // If process inspection fails, preserve anything that might be live.
  if (processes === null) return { buildActive: true, turnActive: true };
  const lines = processes.split(/\r?\n/).filter(Boolean);
  const executable = (line) => line.trim().split(/\s+/, 1)[0].split(/[\\/]/).pop().replace(/\.exe$/i, "");
  const buildActive = lines.some((line) => {
    const exe = executable(line);
    if (/^(cargo|rustc)$/.test(exe)) return true;
    if (/^(bash|sh|zsh)$/.test(exe) && /stage[^\s]*\.sh/i.test(line)) return true;
    if (!/^(node|npm|npx|tauri|vite|tsc)$/.test(exe)) return false;
    return /tauri(\.exe)?\s+build|stage-(update|ui)(\.mjs|\.sh)?|vite(\.js)?\s+(build|dev)|tsc(\.js)?\s+--noemit/i.test(line);
  });
  const turnActive = lines.some((line) => /^(consilium|codex|claude|agy)$/.test(executable(line)));
  return { buildActive, turnActive };
}

function inspectPath(path) {
  let bytes = 0;
  let newestMtimeMs = 0;
  try {
    const st = statSync(path);
    newestMtimeMs = st.mtimeMs;
    if (!st.isDirectory()) return { bytes: st.size, newestMtimeMs };
    bytes += st.size;
    const entries = readdirSync(path, { withFileTypes: true });
    for (const entry of entries) {
      const full = join(path, entry.name);
      try {
        if (entry.isDirectory()) {
          const child = inspectPath(full);
          bytes += child.bytes;
          newestMtimeMs = Math.max(newestMtimeMs, child.newestMtimeMs);
        } else {
          const child = statSync(full);
          bytes += child.size;
          newestMtimeMs = Math.max(newestMtimeMs, child.mtimeMs);
        }
      } catch {}
    }
  } catch {}
  return { bytes, newestMtimeMs };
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
  const detected = activity(opts.customProcessList);
  const buildActive = opts.buildActive ?? detected.buildActive;
  const turnActive = opts.turnActive ?? detected.turnActive;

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
    if (!existsSync(dir)) continue;
    try {
      const entries = readdirSync(dir);
      for (const name of entries) {
        if (TEMP_FILE_PATTERNS.some((re) => re.test(name))) {
          const full = join(dir, name);
          add(full, "temporary artifact", {
            aged: true,
            buildSensitive: true,
            turnSensitive: name.startsWith("consilium-"),
          });
        }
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
  const distDir = join(rootDir, "dist");
  if (existsSync(distDir)) {
    add(distDir, "frontend build (dist/)", { buildSensitive: true });
  }

  const viteCache = join(rootDir, "node_modules", ".vite");
  if (existsSync(viteCache)) {
    add(viteCache, "vite cache", { buildSensitive: true });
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
      if (wt.removable) {
        const kept = wt.branch ? `branch ${wt.branch} kept` : "no branch: it was on a detached commit";
        add(wt.path, `finished worktree (${wt.reason}; ${kept})`, { extra: { worktreeOf: rootDir } });
        continue;
      }
      if (wt.state === "main" || wt.state === "missing") continue;
      // A worktree that stays keeps its source, but a day-old Rust build cache is only disk space.
      const cache = join(wt.path, "src-tauri", "target");
      if (existsSync(cache)) add(cache, "idle worktree build cache", { aged: true, minAge: WORKTREE_MIN_IDLE_MS, buildSensitive: true });
    }
  }

  return targets;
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
    lines.push(`Worktrees: ${others.length} (${removable} finished and removable, ${count("dirty")} with uncommitted files, ${count("unmerged")} with commits not on ${others[0].base ?? "the default branch"})`);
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

export function runClean(opts = {}) {
  const { dryRun = false } = opts;
  const targets = findCleanableTargets(opts);
  const cleanableBytes = targets.reduce((sum, item) => sum + item.bytes, 0);
  let reclaimedBytes = 0;
  let cleanedCount = 0;
  let prune = null;

  for (const item of targets) {
    if (dryRun) {
      console.log(`[dry-run] Would remove: ${item.path} (${item.category}, ${formatBytes(item.bytes)})`);
    } else {
      try {
        if (item.worktreeOf) {
          // Through git, never by deleting the folder: git refuses when a file would be lost.
          (opts.removeWorktree || removeWorktree)(item.worktreeOf, item.path, opts.git || runGit);
          prune = item.worktreeOf;
        } else {
          (opts.remove || rmSync)(item.path, { recursive: true, force: true });
        }
        if (existsSync(item.path)) throw new Error("path still exists after removal");
        cleanedCount++;
        reclaimedBytes += item.bytes;
        console.log(`Removed: ${item.path} (${item.category}, ${formatBytes(item.bytes)})`);
      } catch (err) {
        console.warn(`Could not remove ${item.path}: ${err.message}`);
      }
    }
  }

  if (dryRun) {
    console.log(`[dry-run] Total cleanable: ${targets.length} items, ${formatBytes(cleanableBytes)}.`);
    return { count: targets.length, totalBytes: cleanableBytes, targets };
  }
  if (prune) pruneWorktrees(prune, opts.git || runGit);
  console.log(`Clean complete: ${cleanedCount} items, reclaimed ${formatBytes(reclaimedBytes)}.`);
  return { count: cleanedCount, totalBytes: reclaimedBytes, targets };
}

// Direct CLI invocation
if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  const args = new Set(process.argv.slice(2));
  if (args.has("--help") || args.has("-h")) {
    console.log(`Usage: node scripts/clean.mjs [options]

Options:
  --dry-run   Show items and estimated reclaimed bytes without deleting
  --all       Deep clean: temp artifacts, dist/, cached repos, and src-tauri/target
  --target    Clean src-tauri/target Rust build directory
  --repos     Clean cached shallow repo clones in Consilium data folder
  --worktrees Remove finished agent worktrees and idle worktree build caches
  --data      App-data upkeep: old session-safety snapshots, interrupted saves
  --long-run  Safe clean plus --worktrees and --data, for councils that run for days
  --report    Health report (disk, long conversations, worktrees); deletes nothing
  --force     Ignore the age checks (active work is still preserved)
  -h, --help  Show this help message

Active AI turns, builds, staged updates, and agent capacity locks are always
preserved. If the process table cannot be read, cleanup fails safe.

A worktree is removed only when it has no uncommitted or untracked files, all
of its commits are on the default branch, and it was not used for a day. Its
branch is kept. Conversations and task boards are never touched.
`);
    process.exit(0);
  }

  const dryRun = args.has("--dry-run");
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

  // The scheduled run appends to a log, so each run says when it happened.
  if (longRun) console.log(`Consilium long-run cleanup, ${new Date().toISOString()}`);
  runClean({ dryRun, all, target, repos, worktrees, data, force });
}
