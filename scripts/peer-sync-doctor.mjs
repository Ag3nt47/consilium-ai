#!/usr/bin/env node

import { isUtf8 } from "node:buffer";
import { spawn } from "node:child_process";
import { closeSync, constants, existsSync, fstatSync, lstatSync, openSync, readFileSync, readSync } from "node:fs";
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
/// A packet still queued this long is worth mentioning. On its own it doesn't prove delivery
/// stopped: an old packet can sit behind a live session's replay window, so the doctor reports
/// its age and kind instead of a verdict.
export const OLD_MINUTES = 60;
const RECONCILE_KINDS = new Set(["chat_sync_probe", "chat_sync_request", "chat_sync_page", "chat_sync_ack"]);

/// Chat sync frames answer one connection's probe. The app drops queued ones itself when it
/// reconnects (src-tauri link.rs drop_stale_reconcile_frames); a fresh one belongs to the
/// current session, so the doctor can't tell from the queue alone whether one is stale.
export function isReconcileFrame(packet) {
  return packet?.kind === "chat" && RECONCILE_KINDS.has(packet?.payload?.kind);
}

/// Addresses of this computer's own interfaces, so a saved "route" to itself can be flagged.
export function localAddresses(interfaces) {
  if (interfaces === undefined) {
    // Some restricted hosts allow sockets but deny interface enumeration.
    // Keep "could not check" distinct from "no matching addresses".
    try { interfaces = os.networkInterfaces(); } catch { return null; }
  }
  const addresses = new Set();
  for (const list of Object.values(interfaces)) {
    for (const entry of list || []) {
      if (!entry.internal) addresses.add(entry.address);
    }
  }
  return addresses;
}

/// "chat/message", "chat/chat_sync_probe", "heartbeat"...: what a queued packet is.
export function frameKind(packet) {
  const kind = typeof packet?.kind === "string" ? packet.kind : "unknown";
  const inner = typeof packet?.payload?.kind === "string" ? packet.payload.kind : null;
  return inner ? `${kind}/${inner}` : kind;
}

function routeHost(addr) {
  if (typeof addr !== "string" || addr.includes("://")) return null;
  const match = addr.match(/^\[?([^\]]+?)\]?:\d+$/);
  return match ? match[1] : null;
}

/// Per linked computer: how full its queue is, what is in it and how old it is.
export function inspectQueues(outbox, peers, now = Date.now(), ownAddresses) {
  const names = new Map(peers.map((peer) => [peer?.node_id, typeof peer?.name === "string" ? peer.name : "linked computer"]));
  const routesByPeer = new Map(peers.map((peer) => [peer?.node_id, Array.isArray(peer?.addrs) ? peer.addrs : []]));
  const ids = new Set([...names.keys(), ...Object.keys(outbox || {})]);
  return [...ids].filter(Boolean).map((id) => {
    const queue = Array.isArray(outbox?.[id]) ? outbox[id] : [];
    const stamped = queue.filter((packet) => Number(packet?.timestamp_ms) > 0);
    const oldest = stamped.reduce((a, b) => (Number(b.timestamp_ms) < Number(a.timestamp_ms) ? b : a), stamped[0]);
    // Only the count leaves this function: the report must not carry saved addresses.
    let selfRoutes = 0;
    for (const route of routesByPeer.get(id) || []) {
      const host = routeHost(route);
      if (!host) continue;
      if (ownAddresses === undefined) ownAddresses = localAddresses();
      if (ownAddresses === null) {
        selfRoutes = null;
        break;
      }
      if (ownAddresses.has(host)) selfRoutes++;
    }
    return {
      name: names.get(id) || "unpaired computer",
      queued: queue.length,
      fill: queue.length / OUTBOX_LIMIT,
      syncFrames: queue.filter(isReconcileFrame).length,
      oldestMinutes: oldest ? Math.max(0, Math.floor((now - Number(oldest.timestamp_ms)) / 60000)) : null,
      oldestKind: oldest ? frameKind(oldest) : null,
      selfRoutes,
    };
  });
}

export function defaultDataDir(platform = process.platform, env = process.env, home = os.homedir()) {
  if (env.CONSILIUM_DATA) return path.resolve(env.CONSILIUM_DATA);
  if (env.CONSILIUM_DATA_DIR) return path.resolve(env.CONSILIUM_DATA_DIR);
  if (platform === "darwin") return path.posix.join(home, "Library", "Application Support", APP_ID);
  if (platform === "win32") {
    return path.win32.join(env.APPDATA || path.win32.join(home, "AppData", "Roaming"), APP_ID);
  }
  return path.posix.join(env.XDG_DATA_HOME || path.posix.join(home, ".local", "share"), APP_ID);
}

function parseJsonBytes(bytes) {
  if (!isUtf8(bytes)) throw new Error("Invalid UTF-8");
  return JSON.parse(bytes.toString("utf8"));
}

function openStateFile(file) {
  const noFollow = constants.O_NOFOLLOW ?? 0;
  // Without O_NOFOLLOW a dangling link looks like a missing optional file.
  // lstat catches existing final links but cannot rule out a concurrent swap.
  if (!noFollow && lstatSync(file).isSymbolicLink()) throw new Error("Expected a regular file");
  return openSync(file, constants.O_RDONLY | (constants.O_NONBLOCK ?? 0) | noFollow);
}

// Opening a FIFO for reading can wait forever for a writer. Check the same
// descriptor we read so a file replacement cannot bypass the regular-file check.
function readStateFile(file) {
  const fd = openStateFile(file);
  try {
    if (!fstatSync(fd).isFile()) throw new Error("Expected a regular file");
    return readFileSync(fd);
  } finally {
    closeSync(fd);
  }
}

function jsonFile(file, fallback, required = false) {
  try {
    return { value: parseJsonBytes(readStateFile(file)), error: null };
  } catch (error) {
    if (error.code === "ENOENT") {
      return { value: fallback, error: required ? `missing ${path.basename(file)}` : null };
    }
    return { value: fallback, error: `${path.basename(file)} is not valid JSON or could not be read` };
  }
}

// Inspect complete records only, even when a writer is appending at the same time.
function readRecords(file, tailLimit) {
  const fd = openStateFile(file);
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile()) throw new Error("Expected a regular file");
    const bytes = Buffer.alloc(Math.min(stat.size, tailLimit ?? stat.size));
    const offset = stat.size - bytes.length;
    for (let at = 0; at < bytes.length;) {
      const n = readSync(fd, bytes, at, bytes.length - at, offset + at);
      if (n === 0) throw new Error("File changed during inspection");
      at += n;
    }
    return bytes.subarray(offset ? bytes.indexOf(10) + 1 : 0, bytes.lastIndexOf(10) + 1);
  } finally {
    closeSync(fd);
  }
}

const record = value => value !== null && typeof value === "object" && !Array.isArray(value);
const strings = value => Array.isArray(value) && value.every(item => typeof item === "string");
const isPending = id => /^(?:pending-event|pending-reply|pending):/.test(id);

function applyFilingDelta(pending, line) {
  if (Object.keys(line).some(key => key !== "add" && key !== "remove")) return false;
  for (const changes of [line.remove, line.add]) {
    if (changes === undefined) continue;
    if (!record(changes) || Object.entries(changes).some(([name, ids]) =>
      (name !== "filed" && name !== "chat_relayed") || !strings(ids))) return false;
  }
  for (const id of line.remove?.filed ?? []) pending.delete(id);
  for (const id of line.add?.filed ?? []) if (isPending(id)) pending.add(id);
  return true;
}

// peer_sync.rs saves a marker before writing a chat and removes it after filing.
// Count the saved markers only. Several packets can queue behind one write.
function countPendingFilings(linkDir, checkpoint) {
  if (!record(checkpoint) || (checkpoint.filed !== undefined && !strings(checkpoint.filed))
      || (checkpoint.journal !== undefined && typeof checkpoint.journal !== "string")) return null;
  const pending = new Set((checkpoint.filed ?? []).filter(isPending));
  if (!checkpoint.journal) return pending.size;

  // MirrorFile::open replays only complete lines for this checkpoint generation.
  // A newly folded checkpoint can still have the previous generation beside it.
  let journal;
  try {
    journal = readRecords(path.join(linkDir, "mirrors.journal.jsonl"));
  } catch (error) {
    return error.code === "ENOENT" ? pending.size : null;
  }
  try {
    let start = 0;
    for (;;) {
      const end = journal.indexOf(10, start);
      if (end < 0) return pending.size;
      const line = parseJsonBytes(journal.subarray(start, end));
      if (!record(line)) return null;
      if (start === 0) {
        if (typeof line.generation !== "string" || !Number.isInteger(line.journal)
            || line.journal < 0 || line.journal > 0xffffffff) return null;
        if (line.generation !== checkpoint.journal) return pending.size;
        if (line.journal !== 1) return null;
      } else if (!applyFilingDelta(pending, line)) return null;
      start = end + 1;
    }
  } catch {
    // JSON errors can contain excerpts of private event identifiers.
    return null;
  }
}

// Some work can block before it writes a marker. Look back two checks (stall.rs)
// for the guard's own observation. Never echo the log, which can contain names.
function recentFilingStall(dataDir, warnings) {
  try {
    const lines = readRecords(path.join(dataDir, "stall.log"), 8192).toString("utf8").split(/\r?\n/);
    const now = Date.now();
    for (const line of lines.reverse()) {
      const restart = /^(\d+) peer sync filing worker stalled with (\d+) durable packet\(s\) for \d+ ms; restarting Consilium$/.exec(line);
      const match = restart ?? /^(\d+) peer sync filing worker is stalled with (\d+) durable packet\(s\), but Consilium restarted less than 10 min ago$/.exec(line);
      if (!match) continue;
      const atMs = Number(match[1]), packets = Number(match[2]);
      if (atMs > now || now - atMs > 30_000 || !Number.isSafeInteger(packets) || packets < 1) continue;
      const action = restart ? "restart-requested" : "cooldown";
      const detail = restart ? "A restart was requested." : "The restart cooldown was active.";
      warnings.push(`The guard recently reported a filing stall with ${packets} durable packet(s). ${detail} Check again after recovery.`);
      return { atMs, packets, action };
    }
  } catch (error) {
    if (error.code !== "ENOENT") warnings.push("Could not check recent filing stalls in stall.log.");
  }
  return null;
}

// link.rs inbox_snapshot replays only through the last LF. Check framing and
// JSON here, leaving packet validation and deduplication to the engine.
function inspectInbox(bytes, problems, warnings) {
  let inboxRecords = 0;
  let malformed = 0;
  let start = 0;
  for (;;) {
    const end = bytes.indexOf(10, start);
    if (end < 0) break;
    const line = bytes.subarray(start, end);
    start = end + 1;
    if (!isUtf8(line)) {
      malformed += 1;
      continue;
    }
    const text = line.toString("utf8");
    if (/^[ \t\r\f]*$/.test(text)) continue;
    try {
      JSON.parse(text);
      inboxRecords += 1;
    } catch {
      malformed += 1;
    }
  }
  if (malformed) {
    problems.push(`${malformed} malformed inbox record(s) prevent compaction. The engine retains the original inbox.`);
  }
  const interruptedInboxTail = start < bytes.length;
  if (interruptedInboxTail) {
    warnings.push("One interrupted inbox record lacks a final newline. Startup replay skips it. Check again after writes finish.");
  }
  // Keep the aggregate count used by existing JSON consumers.
  return { inboxRecords, invalidInboxRecords: malformed + Number(interruptedInboxTail), interruptedInboxTail };
}

export function inspectDurableState(dataDir) {
  const linkDir = path.join(dataDir, "link");
  const config = jsonFile(path.join(linkDir, "link.json"), {}, true);
  const outbox = jsonFile(path.join(linkDir, "outbox.json"), {});
  const mirrors = jsonFile(path.join(linkDir, "mirrors.json"), {});
  const problems = [config.error, outbox.error, mirrors.error].filter(Boolean);
  const warnings = [];
  const peers = Array.isArray(config.value?.peers) ? config.value.peers : [];
  // Link::open expects a map of peer IDs to queues. Array indices are never peer IDs.
  let queueMap = outbox.value;
  const invalidMap = queueMap === null || typeof queueMap !== "object" || Array.isArray(queueMap);
  if (invalidMap) {
    problems.push("outbox.json must be an object mapping peer IDs to peer queues.");
    queueMap = {};
  }
  const queues = Object.values(queueMap);
  const queued = queues.reduce((total, queue) => total + (Array.isArray(queue) ? queue.length : 0), 0);
  const invalidQueue = queues.some((queue) => !Array.isArray(queue));
  if (invalidQueue) problems.push("outbox.json has an invalid peer queue");
  // Link::open reads the entire map. One malformed queue prevents retry of the others.
  const invalidOutbox = Boolean(outbox.error || invalidMap || invalidQueue);
  if (queued > 0) warnings.push(invalidOutbox
    ? `${queued} packet(s) found in readable queues. Preserve outbox.json before attempting recovery.`
    : `${queued} packet(s) are queued for authenticated retry`);
  const queueHealth = inspectQueues(queueMap, peers);
  if (queueHealth.some((queue) => queue.selfRoutes === null)) {
    warnings.push("Network interfaces unavailable. Could not check whether saved routes point to this computer.");
  }
  for (const queue of queueHealth) {
    const pct = Math.round(queue.fill * 100);
    const line = `queue to ${queue.name}: ${queue.queued} of ${OUTBOX_LIMIT} (${pct}%)`
      + (queue.oldestMinutes === null ? "" : `, oldest waiting ${queue.oldestMinutes} min (${queue.oldestKind})`);
    if (queue.fill >= QUEUE_PROBLEM_FRACTION) problems.push(`${line}; new messages to it will soon be refused`);
    else if (queue.fill >= QUEUE_WARN_FRACTION) warnings.push(`${line}; it is not taking packets fast enough`);
    else if (queue.oldestMinutes !== null && queue.oldestMinutes >= OLD_MINUTES) {
      warnings.push(`${line}; not acknowledged for over an hour (the computer may be offline; check again to see whether the queue moves)`);
    }
    if (queue.syncFrames > 0) {
      warnings.push(`${queue.syncFrames} chat sync frame(s) queued for ${queue.name}; the app drops any left over when it reconnects`);
    }
    if (queue.selfRoutes > 0) {
      warnings.push(`${queue.selfRoutes} saved route(s) for ${queue.name} point to this computer's own address`);
    }
  }

  const inboxPath = path.join(linkDir, "inbox.jsonl");
  let inbox;
  try {
    inbox = inspectInbox(readStateFile(inboxPath), problems, warnings);
  } catch (error) {
    if (error.code === "ENOENT") {
      inbox = inspectInbox(Buffer.alloc(0), problems, warnings);
    } else {
      problems.push("inbox.jsonl could not be read. Preserve the file and check again.");
      inbox = { inboxRecords: null, invalidInboxRecords: null, interruptedInboxTail: null };
    }
  }
  const map = mirrors.value?.map;
  const mirrorCount = map && typeof map === "object" && !Array.isArray(map) ? Object.keys(map).length : 0;
  const pendingFilingMarkers = mirrors.error ? null : countPendingFilings(linkDir, mirrors.value);
  if (pendingFilingMarkers === null && !mirrors.error) {
    problems.push("Could not read filing state from mirrors.json and mirrors.journal.jsonl. Preserve both files and check again.");
  } else if (pendingFilingMarkers > 0) {
    warnings.push(`${pendingFilingMarkers} pending local filing marker(s). A write may be in progress. Check again after sync settles.`);
  }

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
    invalidOutbox,
    queueHealth,
    ...inbox,
    stateReadFailed: Boolean(config.error || outbox.error || pendingFilingMarkers === null || inbox.inboxRecords === null),
    mirrorCount,
    pendingFilingMarkers,
    recentFilingStall: recentFilingStall(dataDir, warnings),
    problems,
    warnings,
  };
}

// Match peerlink_greeting in link.rs. A greeting identifies the protocol only.
// Read one bounded challenge and disconnect without sending any user or pairing data.
export function probeListener(port = PORT, timeoutMs = 750) {
  return new Promise((resolve) => {
    const socket = net.createConnection({ host: "127.0.0.1", port });
    let connected = false;
    let line = Buffer.alloc(0);
    let finished = false;
    const finish = (state) => {
      if (finished) return;
      finished = true;
      clearTimeout(deadline);
      socket.destroy();
      resolve(state);
    };
    const unavailable = () => finish(connected ? "occupied" : "unavailable");
    // A trickle of bytes must not postpone the deadline.
    const deadline = setTimeout(unavailable, timeoutMs);
    socket.once("connect", () => { connected = true; });
    socket.once("error", error => {
      if (!connected && error.code === "ECONNREFUSED") finish("closed");
      else unavailable();
    });
    socket.once("close", unavailable);
    socket.on("data", chunk => {
      line = Buffer.concat([line, chunk.subarray(0, 256 - line.length)]);
      const end = line.indexOf(10);
      if (end < 0) {
        if (line.length === 256) finish("occupied");
        return;
      }
      try {
        const frame = JSON.parse(line.toString("utf8", 0, end));
        if (frame?.t === "challenge" && typeof frame.nonce === "string" && /^[a-f0-9]{32}$/i.test(frame.nonce)) {
          finish("peerlink");
          return;
        }
      } catch { /* Unrelated service. Never include its response in diagnostics. */ }
      finish("occupied");
    });
  });
}

export async function listenerUp(port = PORT, timeoutMs = 750) {
  return await probeListener(port, timeoutMs) === "peerlink";
}

const probeProblem = (state) => state === "occupied"
  ? "Port 8470 accepted a connection without a valid PeerLink greeting. Check for a busy app or another service."
  : state === "unavailable" ? "Could not check the local PeerLink port."
  : "Consilium is not listening on PeerLink port 8470";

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

export async function startIfNeeded(report, { platform = process.platform, env = process.env, port = PORT } = {}) {
  const state = await probeListener(port);
  if (state === "peerlink") return { attempted: false, started: true, detail: "PeerLink listener is already running" };
  if (state !== "closed") return { attempted: false, started: false, detail: probeProblem(state) };
  if (report.stateReadFailed) {
    return { attempted: false, started: false, detail: "Saved sync state could not be read. Check the reported files before starting Consilium." };
  }
  if (!report.enabled || report.peerCount === 0) {
    return { attempted: false, started: false, detail: "Sync is not enabled with a saved peer, so no app was started" };
  }
  if (report.invalidOutbox) {
    return { attempted: false, started: false, detail: "Check the reported outbox.json problem before starting Consilium." };
  }
  if (env.CONSILIUM_DATA || env.CONSILIUM_DATA_DIR
      || (report.dataDir && path.resolve(report.dataDir) !== path.resolve(defaultDataDir(platform, env)))) {
    return { attempted: false, started: false, detail: "Open Consilium with the selected custom profile and check again." };
  }
  const launch = launchCommand(platform, env);
  if (!launch) return { attempted: false, started: false, detail: "Could not locate the installed Consilium app" };
  const launched = await new Promise(resolve => {
    const child = spawn(launch.command, launch.args, { detached: true, stdio: "ignore", windowsHide: true });
    child.once("error", () => resolve(false));
    child.once("spawn", () => { child.unref(); resolve(true); });
  });
  if (!launched) return { attempted: true, started: false, detail: "Could not start the installed Consilium app" };
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 500));
    if (await listenerUp(port, Math.max(1, Math.min(750, deadline - Date.now())))) return { attempted: true, started: true, detail: "Started Consilium and restored the PeerLink listener" };
  }
  return { attempted: true, started: false, detail: "Consilium was launched, but PeerLink did not start within 10 seconds" };
}

export function parseDoctorArgs(argv) {
  const options = { dataDir: null, json: false, repair: false };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--json") options.json = true;
    else if (arg === "--repair") options.repair = true;
    else if (arg === "--data") {
      // An incomplete override must never let repair fall back to the default profile.
      if (options.dataDir !== null) throw new Error("Specify --data only once.");
      const dir = argv[++index];
      if (!dir?.trim() || dir.startsWith("-")) {
        throw new Error("--data requires a directory. Use ./ before a name that starts with a dash.");
      }
      options.dataDir = dir;
    } else throw new Error(`Unknown option: ${arg}`);
  }
  return options;
}

async function main() {
  const options = parseDoctorArgs(process.argv.slice(2));
  const report = inspectDurableState(path.resolve(options.dataDir ?? defaultDataDir()));
  // Read-only on the queue: a closed listener doesn't prove no app owns the profile, and the
  // engine already drops stale sync frames when it reconnects (link.rs drop_stale_reconcile_frames).
  const repair = options.repair ? await startIfNeeded(report) : null;
  const listener = await probeListener();
  const listening = listener === "peerlink";
  if (report.enabled && report.peerCount > 0 && !listening) {
    report.problems.push(probeProblem(listener));
  }
  const result = { ...report, listening, listener, repair };
  if (options.json) {
    console.log(JSON.stringify(result, null, 2));
  } else {
    const status = result.problems.length ? "needs attention"
      : result.recentFilingStall ? "recent filing stall" : result.pendingFilingMarkers ? "filing pending" : "ready";
    console.log(`Peer sync: ${status}`);
    console.log(`App listener: ${listening ? "PeerLink greeting received" : listener}`);
    console.log(`Saved peers: ${report.peerCount}; mirrored chats: ${report.mirrorCount}; queued packets: ${report.queued}`);
    for (const warning of report.warnings) console.log(`Warning: ${warning}`);
    for (const problem of report.problems) console.error(`Problem: ${problem}`);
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
