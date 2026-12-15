#!/usr/bin/env node

import { spawn } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const APP_ID = "io.github.ag3nt47.consilium";
const PORT = 8470;
/// Keep in step with OUTBOX_LIMIT in src-tauri/src/link.rs.
export const OUTBOX_LIMIT = 5000;
/// A queue this full means the linked computer is not taking packets: say so before it fills.
export const QUEUE_WARN_FRACTION = 0.5;
export const QUEUE_PROBLEM_FRACTION = 0.8;
/// A packet still queued this long after it was written means acknowledgements have stopped.
export const STUCK_MINUTES = 60;
const RECONCILE_KINDS = new Set(["chat_sync_probe", "chat_sync_request", "chat_sync_page", "chat_sync_ack"]);

/// Chat sync frames answer one connection's probe; a linked computer ignores them after it
/// reconnects, so a queued one is only dead weight (src-tauri link.rs drop_stale_reconcile_frames).
export function isStaleReconcileFrame(packet) {
  return packet?.kind === "chat" && RECONCILE_KINDS.has(packet?.payload?.kind);
}

/// Addresses of this computer's own interfaces, so a saved "route" to itself can be flagged.
export function localAddresses(interfaces = os.networkInterfaces()) {
  const addresses = new Set();
  for (const list of Object.values(interfaces)) {
    for (const entry of list || []) {
      if (!entry.internal) addresses.add(entry.address);
    }
  }
  return addresses;
}

function routeHost(addr) {
  if (typeof addr !== "string" || addr.includes("://")) return null;
  const match = addr.match(/^\[?([^\]]+?)\]?:\d+$/);
  return match ? match[1] : null;
}

/// Per linked computer: how full its queue is, what is in it and how old it is.
export function inspectQueues(outbox, peers, now = Date.now(), ownAddresses = localAddresses()) {
  const names = new Map(peers.map((peer) => [peer?.node_id, typeof peer?.name === "string" ? peer.name : "linked computer"]));
  const routesByPeer = new Map(peers.map((peer) => [peer?.node_id, Array.isArray(peer?.addrs) ? peer.addrs : []]));
  const ids = new Set([...names.keys(), ...Object.keys(outbox || {})]);
  return [...ids].filter(Boolean).map((id) => {
    const queue = Array.isArray(outbox?.[id]) ? outbox[id] : [];
    const stamps = queue.map((packet) => Number(packet?.timestamp_ms)).filter((ms) => ms > 0);
    const selfRoutes = (routesByPeer.get(id) || []).filter((addr) => ownAddresses.has(routeHost(addr)));
    return {
      name: names.get(id) || "unpaired computer",
      queued: queue.length,
      fill: queue.length / OUTBOX_LIMIT,
      staleSyncFrames: queue.filter(isStaleReconcileFrame).length,
      oldestMinutes: stamps.length ? Math.max(0, Math.floor((now - Math.min(...stamps)) / 60000)) : null,
      selfRoutes,
    };
  });
}

/// Removes queued chat sync frames from outbox.json after backing it up. Only safe while the
/// app is closed: a running app owns the file and rewrites it from memory.
export function trimStaleSyncFrames(dataDir, now = Date.now()) {
  const file = path.join(dataDir, "link", "outbox.json");
  const outbox = JSON.parse(readFileSync(file, "utf8"));
  let removed = 0;
  for (const [id, queue] of Object.entries(outbox)) {
    if (!Array.isArray(queue)) continue;
    const kept = queue.filter((packet) => !isStaleReconcileFrame(packet));
    removed += queue.length - kept.length;
    outbox[id] = kept;
  }
  if (removed === 0) return { removed, backup: null };
  const backup = path.join(dataDir, "link", `outbox.before-trim-${now}.json`);
  copyFileSync(file, backup);
  const temp = `${file}.trim-${now}.tmp`;
  writeFileSync(temp, JSON.stringify(outbox));
  renameSync(temp, file);
  return { removed, backup };
}

export function defaultDataDir(platform = process.platform, env = process.env, home = os.homedir()) {
  if (env.CONSILIUM_DATA_DIR) return path.resolve(env.CONSILIUM_DATA_DIR);
  if (platform === "darwin") return path.posix.join(home, "Library", "Application Support", APP_ID);
  if (platform === "win32") {
    return path.win32.join(env.APPDATA || path.win32.join(home, "AppData", "Roaming"), APP_ID);
  }
  return path.posix.join(env.XDG_DATA_HOME || path.posix.join(home, ".local", "share"), APP_ID);
}

function jsonFile(file, fallback, required = false) {
  try {
    return { value: JSON.parse(readFileSync(file, "utf8")), error: null };
  } catch (error) {
    if (!existsSync(file)) {
      return { value: fallback, error: required ? `missing ${path.basename(file)}` : null };
    }
    return { value: fallback, error: `${path.basename(file)} is not valid JSON: ${error.message}` };
  }
}

export function inspectDurableState(dataDir) {
  const linkDir = path.join(dataDir, "link");
  const config = jsonFile(path.join(linkDir, "link.json"), {}, true);
  const outbox = jsonFile(path.join(linkDir, "outbox.json"), {});
  const mirrors = jsonFile(path.join(linkDir, "mirrors.json"), {});
  const problems = [config.error, outbox.error, mirrors.error].filter(Boolean);
  const warnings = [];
  const peers = Array.isArray(config.value?.peers) ? config.value.peers : [];
  const queues = outbox.value && typeof outbox.value === "object" && !Array.isArray(outbox.value)
    ? Object.values(outbox.value)
    : [];
  const queued = queues.reduce((total, queue) => total + (Array.isArray(queue) ? queue.length : 0), 0);
  if (queues.some((queue) => !Array.isArray(queue))) problems.push("outbox.json has an invalid peer queue");
  if (queued > 0) warnings.push(`${queued} packet(s) are queued for authenticated retry`);
  const queueHealth = inspectQueues(outbox.value && typeof outbox.value === "object" ? outbox.value : {}, peers);
  for (const queue of queueHealth) {
    const pct = Math.round(queue.fill * 100);
    const line = `queue to ${queue.name}: ${queue.queued} of ${OUTBOX_LIMIT} (${pct}%)`
      + (queue.oldestMinutes === null ? "" : `, oldest waiting ${queue.oldestMinutes} min`);
    if (queue.fill >= QUEUE_PROBLEM_FRACTION) problems.push(`${line}; new messages to it will soon be refused`);
    else if (queue.oldestMinutes !== null && queue.oldestMinutes >= STUCK_MINUTES) {
      problems.push(`${line}; nothing has been delivered to it for over an hour (it is offline, or sync with it is stuck)`);
    }
    else if (queue.fill >= QUEUE_WARN_FRACTION) warnings.push(`${line}; it is not taking packets fast enough`);
    if (queue.staleSyncFrames > 0) {
      warnings.push(`${queue.staleSyncFrames} stale chat sync frame(s) queued for ${queue.name}; Consilium 0.3.79+ drops them on reconnect, or run sync:repair while the app is closed`);
    }
    for (const route of queue.selfRoutes) warnings.push(`saved route ${route} for ${queue.name} is this computer's own address`);
  }

  let inboxRecords = 0;
  let invalidInboxRecords = 0;
  const inboxPath = path.join(linkDir, "inbox.jsonl");
  if (existsSync(inboxPath)) {
    for (const line of readFileSync(inboxPath, "utf8").split(/\r?\n/).filter(Boolean)) {
      try {
        JSON.parse(line);
        inboxRecords += 1;
      } catch {
        invalidInboxRecords += 1;
      }
    }
    if (invalidInboxRecords > 0) {
      warnings.push(`${invalidInboxRecords} interrupted inbox record(s) will be repaired by the engine before the next append`);
    }
  }
  const map = mirrors.value?.map;
  const mirrorCount = map && typeof map === "object" && !Array.isArray(map) ? Object.keys(map).length : 0;

  return {
    dataDir,
    enabled: config.value?.enabled === true,
    localName: typeof config.value?.name === "string" ? config.value.name : null,
    peerCount: peers.length,
    peers: peers.map((peer) => ({
      name: typeof peer?.name === "string" ? peer.name : "linked computer",
      routeCount: Array.isArray(peer?.addrs) ? peer.addrs.length : 0,
    })),
    queued,
    queueHealth,
    inboxRecords,
    invalidInboxRecords,
    mirrorCount,
    problems,
    warnings,
  };
}

export function listenerUp(port = PORT, timeoutMs = 750) {
  return new Promise((resolve) => {
    const socket = net.createConnection({ host: "127.0.0.1", port });
    const finish = (up) => {
      socket.removeAllListeners();
      socket.destroy();
      resolve(up);
    };
    socket.setTimeout(timeoutMs, () => finish(false));
    socket.once("connect", () => finish(true));
    socket.once("error", () => finish(false));
  });
}

export function launchCommand(platform = process.platform, env = process.env) {
  if (platform === "darwin") return { command: "/usr/bin/open", args: ["-a", "Consilium"] };
  if (platform === "win32") {
    const candidates = [
      env.LOCALAPPDATA && path.win32.join(env.LOCALAPPDATA, "Consilium", "Consilium.exe"),
      env.LOCALAPPDATA && path.win32.join(env.LOCALAPPDATA, "Programs", "Consilium", "Consilium.exe"),
      env.ProgramFiles && path.win32.join(env.ProgramFiles, "Consilium", "Consilium.exe"),
    ].filter(Boolean);
    const command = candidates.find(existsSync);
    return command ? { command, args: [] } : null;
  }
  const candidates = [env.APPIMAGE, "/usr/bin/consilium", "/usr/local/bin/consilium"].filter(Boolean);
  const command = candidates.find(existsSync);
  return command ? { command, args: [] } : null;
}

export async function startIfNeeded(report, { platform = process.platform, env = process.env } = {}) {
  if (await listenerUp()) return { attempted: false, started: true, detail: "PeerLink listener is already running" };
  if (!report.enabled || report.peerCount === 0) {
    return { attempted: false, started: false, detail: "Sync is not enabled with a saved peer, so no app was started" };
  }
  const launch = launchCommand(platform, env);
  if (!launch) return { attempted: false, started: false, detail: "Could not locate the installed Consilium app" };
  const child = spawn(launch.command, launch.args, { detached: true, stdio: "ignore", windowsHide: true });
  child.unref();
  for (let attempt = 0; attempt < 20; attempt += 1) {
    await new Promise((resolve) => setTimeout(resolve, 500));
    if (await listenerUp()) return { attempted: true, started: true, detail: "Started Consilium and restored the PeerLink listener" };
  }
  return { attempted: true, started: false, detail: "Consilium was launched, but PeerLink did not start within 10 seconds" };
}

function args(argv) {
  const options = { dataDir: null, json: false, repair: false };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--json") options.json = true;
    else if (arg === "--repair") options.repair = true;
    else if (arg === "--data") options.dataDir = argv[++index];
    else throw new Error(`Unknown option: ${arg}`);
  }
  return options;
}

async function main() {
  const options = args(process.argv.slice(2));
  const report = inspectDurableState(path.resolve(options.dataDir || defaultDataDir()));
  const listeningBefore = await listenerUp();
  let trim = null;
  if (options.repair && !listeningBefore && report.queueHealth.some((queue) => queue.staleSyncFrames > 0)) {
    // The app is closed, so the file is ours: trim before it starts and replays them.
    trim = trimStaleSyncFrames(report.dataDir);
  }
  const repair = options.repair ? await startIfNeeded(report) : null;
  const listening = repair?.started ?? listeningBefore;
  if (report.enabled && report.peerCount > 0 && !listening) {
    report.problems.push("Consilium is not listening on PeerLink port 8470");
  }
  const result = { ...report, listening, repair, trim };
  if (options.json) {
    console.log(JSON.stringify(result, null, 2));
  } else {
    console.log(`Peer sync: ${result.problems.length === 0 ? "ready" : "needs attention"}`);
    console.log(`App listener: ${listening ? "running" : "not reachable"}`);
    console.log(`Saved peers: ${report.peerCount}; mirrored chats: ${report.mirrorCount}; queued packets: ${report.queued}`);
    for (const warning of report.warnings) console.log(`Warning: ${warning}`);
    for (const problem of report.problems) console.error(`Problem: ${problem}`);
    if (trim?.removed) console.log(`Repair: removed ${trim.removed} stale chat sync frame(s); backup at ${trim.backup}`);
    if (repair) console.log(`Repair: ${repair.detail}`);
  }
  process.exitCode = result.problems.length === 0 ? 0 : 1;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(`peer-sync-doctor: ${error.message}`);
    process.exitCode = 2;
  });
}
