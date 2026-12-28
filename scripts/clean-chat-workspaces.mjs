// Workspace paths come only from the local app layout. A selected project is
// evidence to keep a directory, never authority to delete one.
import { execFileSync } from "node:child_process";
import { createHash, randomUUID } from "node:crypto";
import { closeSync, fstatSync, lstatSync, openSync, readFileSync, readSync, readdirSync, realpathSync, renameSync, rmdirSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { isAbsolute, join, relative, resolve } from "node:path";
import { isInside } from "./clean-worktrees.mjs";
import { inspectBuild } from "./clean-builds.mjs";

const ID = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/;
const DAY = 86_400_000;
const MARK = "cleanup-eligible.json";
const requireSafe = condition => { if (!condition) throw new Error("Unverified chat workspace"); };
const timestamp = n => { requireSafe(Number.isSafeInteger(n) && n > 0); return n; };

function stat(path) {
  try { return lstatSync(path); }
  catch (error) { if (error.code !== "ENOENT") throw error; }
}

function directory(path, device) {
  const info = lstatSync(path);
  requireSafe(info.isDirectory() && (device === undefined || device === info.dev)
    && relative(path, realpathSync.native(path)) === "");
  return info;
}

function regular(path) {
  const info = lstatSync(path);
  requireSafe(info.isFile() && info.nlink === 1);
  return info;
}

function small(path, limit = 1024 * 1024) {
  requireSafe(regular(path).size <= limit);
  return readFileSync(path, "utf8");
}

function json(path, limit) {
  const obj = JSON.parse(small(path, limit));
  requireSafe(obj && typeof obj === "object" && !Array.isArray(obj));
  return obj;
}

function owned(file, id) {
  const value = json(file);
  requireSafe(value.version === 1 && value.conversation === id);
  return value;
}

// The log can be much larger than memory. A truncated or unreadable final
// event is insufficient evidence to remove anything.
function journalTime(path) {
  const info = regular(path);
  if (!info.size) return info.mtimeMs;
  const bytes = Buffer.alloc(Math.min(info.size, 1024 * 1024));
  const fd = openSync(path, "r");
  try { requireSafe(readSync(fd, bytes, 0, bytes.length, info.size - bytes.length) === bytes.length); }
  finally { closeSync(fd); }
  const tail = bytes.toString("utf8").trimEnd();
  return Math.max(info.mtimeMs, timestamp(JSON.parse(tail.slice(tail.lastIndexOf("\n") + 1)).ts));
}

function checkSelection(value, work) {
  if (value == null) return;
  requireSafe(typeof value === "string" && isAbsolute(value));
  const path = process.platform === "win32" ? value.replace(/^\\\\\?\\(?=[a-z]:)/i, "") : value;
  requireSafe(!isInside(path, work) && !isInside(work, path));
}

// Mirrors valid_replica_id and valid_record_key in src-tauri/src/tasks.rs.
// Keep the 64-bit counter as text so the last valid value never rounds up.
function validRecordKey(key) {
  if (typeof key !== "string") return false;
  const match = /^[A-Za-z0-9_-]{1,96}:([0-9a-fA-F]{16})$/.exec(key);
  return !!match && !/^(?:0{16}|[fF]{16})$/.test(match[1]);
}

function lastActivity(data, home, id, work, now) {
  const used = join(home, "last-used");
  const raw = small(used, 64).trim();
  requireSafe(/^\d+$/.test(raw));
  let newest = Math.max(timestamp(Number(raw)), regular(used).mtimeMs, regular(join(home, "owner.json")).mtimeMs);
  requireSafe(now - newest >= 7 * DAY);
  const turns = join(data, "turns.json");
  if (stat(turns)) requireSafe(!Object.hasOwn(json(turns, 32 * 1024 * 1024), id));
  const council = join(data, "council.json");
  if (stat(council)) checkSelection(json(council, 16 * 1024 * 1024).default_workspace, work);
  const conversations = join(data, "conversations");
  if (stat(conversations)) {
    directory(conversations);
    for (const name of readdirSync(conversations)) {
      if (!name.endsWith(".json") || !ID.test(name.slice(0, -5).toLowerCase())) continue;
      const path = join(conversations, name);
      const meta = json(path);
      checkSelection(meta.workspace, work);
      if (name === id + ".json") {
        requireSafe(meta.id === id);
        newest = Math.max(newest, regular(path).mtimeMs, timestamp(meta.updated));
      }
    }
    const log = join(conversations, id + ".jsonl");
    if (stat(log)) newest = Math.max(newest, journalTime(log));
  }
  const manifest = join(home, "tasks.json");
  let taskProof = null;
  if (stat(manifest)) {
    const evidence = owned(manifest, id);
    requireSafe(Object.keys(evidence).length === 3);
    const { keys } = evidence;
    requireSafe(Array.isArray(keys) && keys.length > 0 && keys.every(validRecordKey) && new Set(keys).size === keys.length);
    const board = json(join(conversations, "network.tasks.json"), 64 * 1024 * 1024);
    requireSafe(board.version === 1 && board.id === "network-task-board-v1");
    const { records, tombstones = {} } = board;
    const evidenceHash = createHash("sha256");
    newest = Math.max(newest, regular(manifest).mtimeMs);
    for (const key of keys) {
      requireSafe(Object.hasOwn(records, key) && !Object.hasOwn(tombstones, key));
      const record = records[key];
      requireSafe(record.key === key && record.task.status === "done");
      newest = Math.max(newest, timestamp(record.task.updated));
      evidenceHash.update(JSON.stringify([key, record.task.updated]));
    }
    taskProof = evidenceHash.digest("hex");
  }
  return { newest, taskProof };
}

// A complete private clone can be reproduced from origin/main. Linked
// worktrees, local-only branches, stashes and ignored files are retained.
function cleanClone(root, work) {
  const dot = join(root, ".git");
  directory(dot);
  for (const name of ["commondir", "objects/info/alternates", "modules", "worktrees", "index.lock",
    "rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "sequencer"]) {
    requireSafe(!stat(join(dot, name)));
  }
  requireSafe(!stat(join(root, ".gitmodules")));
  requireSafe(!/^\s*(?:\[\s*(?:include|filter|submodule)|(?:worktree|fsmonitor|hooksPath)\s*=)/im.test(small(join(dot, "config"))));
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^GIT_/i.test(key)));
  Object.assign(env, { GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null", GIT_OPTIONAL_LOCKS: "0",
    GIT_TERMINAL_PROMPT: "0", GIT_NO_LAZY_FETCH: "1", GIT_NO_REPLACE_OBJECTS: "1" });
  const git = (...args) => execFileSync("git", ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", ...args],
    { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], windowsHide: true, timeout: 30_000, maxBuffer: 16 * 1024 * 1024 });
  requireSafe(relative(root, git("rev-parse", "--show-toplevel").trim()) === "");
  const remote = git("remote", "get-url", "origin").trim();
  requireSafe(remote && !remote.startsWith("file:"));
  if (isAbsolute(remote) || !remote.includes(":")) {
    const source = resolve(root, remote);
    requireSafe(stat(source)?.isDirectory() && !isInside(source, work));
  }
  const main = "refs/remotes/origin/main";
  git("merge-base", "--is-ancestor", "HEAD", main);
  requireSafe(!git("for-each-ref", "--format=%(refname)", "--no-merged=" + main, "refs/heads", "refs/tags"));
  requireSafe(!git("for-each-ref", "--format=%(refname)", "refs/stash", "refs/replace"));
  requireSafe(!git("status", "--porcelain=v1", "-z", "--ignored", "--untracked-files=all", "--ignore-submodules=none"));
  // Reject assume-unchanged, skip-worktree, unmerged entries and gitlinks.
  requireSafe(git("ls-files", "--stage", "-v", "-z").split("\0").every(line => !line || /^H 100(?:644|755) /.test(line)));
}

function snapshot(work, device, now) {
  const hash = createHash("sha256");
  let bytes = 0;
  function walk(path) {
    const s = lstatSync(path, { bigint: true });
    requireSafe(s.dev === BigInt(device) && (s.isDirectory() || (s.isFile() && s.nlink === 1n)));
    requireSafe(now - Number(s.mtimeMs) >= 7 * DAY);
    hash.update(JSON.stringify([relative(work, path), String(s.ino), String(s.mtimeNs), String(s.size)]));
    if (s.isFile()) {
      // Preserve manually saved releases and backups even inside build folders.
      requireSafe(!/^target[\\/].*\.(?:zip|7z|rar|tar|tgz|gz|xz|zst|bak|msi|dmg|deb|rpm|appimage)$/i.test(relative(work, path)));
      bytes += Number(s.size);
    }
    else for (const name of readdirSync(path).sort()) walk(join(path, name));
  }
  walk(work);
  return { bytes, digest: hash.digest("hex") };
}

function contents(work, taskProof, now) {
  const names = readdirSync(work);
  if (!names.length) return "empty";
  // Only fully published clones offer independent completion evidence. Even
  // one non-Git cache in a mixed workspace requires verified Done records.
  if (names.includes(".git")) cleanClone(work, work);
  else for (const name of names) {
    const child = join(work, name);
    if (stat(join(child, ".git"))) { cleanClone(child, work); continue; }
    requireSafe(taskProof && name === "target");
    const files = readdirSync(child);
    requireSafe(files.some(f => f === "debug" || f === "release"));
    for (const f of files) {
      if (f === ".rustc_info.json") continue;
      if (f === "CACHEDIR.TAG") requireSafe(small(join(child, f)).startsWith("Signature: 8a477f597d28d172789f06886806bc55"));
      else requireSafe(inspectBuild(child, f, () => ({ bytes: 0, newestMtimeMs: 0 }), now));
    }
  }
  return "reproducible";
}

function paths(data, id) {
  requireSafe(ID.test(id) && isAbsolute(data));
  const root = join(data, "chat-workspaces");
  const home = join(root, id);
  const work = join(home, "work");
  const device = directory(data).dev;
  directory(root, device);
  directory(home, device);
  const owner = join(home, "owner.json");
  requireSafe(regular(owner).size <= 1024 && Object.keys(owned(owner, id)).length === 2);
  if (process.platform === "linux") {
    // Bind mounts can share a device number with the containing filesystem.
    for (const line of readFileSync("/proc/self/mountinfo", "utf8").trim().split("\n")) {
      const mount = line.split(" ")[4].replace(/\\([0-7]{3})/g, (_, octal) => String.fromCharCode(parseInt(octal, 8)));
      requireSafe(mount !== root && mount !== home && mount !== work && !mount.startsWith(work + "/"));
    }
  }
  return { home, work, device, lock: join(home, "cleaning"), marker: join(home, MARK) };
}

function review(data, id, now, underLock = false) {
  const { home, work, device, lock, marker } = paths(data, id);
  if (!underLock && stat(lock)) return;
  const marked = stat(marker) && owned(marker, id);
  try {
    directory(work, device);
    requireSafe(!isInside(process.cwd(), work));
    const { newest, taskProof } = lastActivity(data, home, id, work, now);
    requireSafe(now - newest >= 7 * DAY);
    const { bytes, digest } = snapshot(work, device, now);
    const kind = contents(work, taskProof, now);
    // A previously observed task assignment must not silently turn into an
    // unassigned Git workspace when the evidence file disappears.
    if (kind !== "empty" && marked?.hadTasks && !taskProof) return;
    const fingerprint = [digest, newest, taskProof].join(":");
    const same = marked && marked.fingerprint === fingerprint;
    const ready = kind === "empty" || (same && now - Math.max(timestamp(marked.observed), regular(marker).mtimeMs) >= DAY);
    const action = ready ? "remove" : same ? "wait" : "mark";
    return { path: work, bytes, category: "idle chat workspace", chatWorkspace: { id, fingerprint, digest, kind, action, hadTasks: !!taskProof } };
  } catch {
    if (marked) return { path: work, bytes: 0, chatWorkspace: { id, action: "clear" } };
  }
}

export function chatWorkspaces(data, now) {
  const items = [];
  try {
    const root = join(data, "chat-workspaces");
    directory(root, directory(data).dev);
    for (const id of readdirSync(root)) {
      if (!ID.test(id)) continue;
      try {
        const item = review(data, id, now);
        if (item) items.push(item);
      } catch { /* A lock, unreadable sidecar or unverified path always wins. */ }
    }
  } catch { /* Missing, moved or inaccessible workspace root. */ }
  return items;
}

// Use the same exclusive gate as the app. The review is repeated after
// admission. A concurrent file creation also prevents a plain rmdir.
export function applyChatWorkspace(data, item, now, busy) {
  const { id, fingerprint, action } = item.chatWorkspace;
  const { home, work, device, lock, marker } = paths(data, id);
  requireSafe(item.path === work);
  const fd = openSync(lock, "wx");
  const held = fstatSync(fd, { bigint: true });
  const ours = () => {
    const file = lstatSync(lock, { bigint: true });
    return file.isFile() && file.dev === held.dev && file.ino === held.ino;
  };
  try {
    if (busy()) return false;
    const next = review(data, id, now, true)?.chatWorkspace;
    if (!next) return false;
    if (next.action === "clear" || next.action === "mark") {
      if (stat(marker)) { owned(marker, id); unlinkSync(marker); }
      if (next.action === "mark") {
        writeFileSync(marker, JSON.stringify({ version: 1, conversation: id, observed: now, fingerprint: next.fingerprint,
          hadTasks: next.hadTasks }), { flag: "wx" });
        console.log(`Marked idle chat workspace for a second check after 24 hours: ${work}`);
      }
      return false;
    }
    if (action !== "remove" || next.action !== action || next.fingerprint !== fingerprint) return false;
    if (!ours() || busy()) return false;
    const { newest, taskProof } = lastActivity(data, home, id, work, now);
    if ([next.digest, newest, taskProof].join(":") !== fingerprint) return false;
    if (next.kind === "empty") rmdirSync(work);
    else {
      // Recheck the exact tree under a private name, so a recreated work/
      // or a late file cannot be swept up by the recursive removal.
      const isolated = join(home, ".cleaning-" + randomUUID());
      renameSync(work, isolated);
      try {
        requireSafe(snapshot(isolated, device, now).digest === next.digest);
        rmSync(isolated, { recursive: true });
      } catch (error) {
        if (!stat(work)) renameSync(isolated, work);
        throw error;
      }
    }
    if (stat(marker)) { owned(marker, id); unlinkSync(marker); }
    return true;
  } finally {
    try { if (ours()) unlinkSync(lock); }
    finally { closeSync(fd); }
  }
}
