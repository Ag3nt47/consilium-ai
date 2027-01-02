import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import net from "node:net";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  defaultDataDir, probeListener, startIfNeeded, OUTBOX_LIMIT, frameKind, inspectDurableState, inspectQueues, isReconcileFrame,
} from "../scripts/peer-sync-doctor.mjs";

const chat = (kind, minutesAgo, now) => ({ id: `${kind}-${Math.random()}`, kind: "chat", timestamp_ms: now - minutesAgo * 60000, payload: { kind } });

test("the doctor's queue limit matches the engine's", () => {
  const link = readFileSync(new URL("../src-tauri/src/link.rs", import.meta.url), "utf8");
  assert.match(link, new RegExp(`const OUTBOX_LIMIT: usize = ${OUTBOX_LIMIT};`));
});

test("only chat sync control frames count as sync frames", () => {
  for (const kind of ["chat_sync_probe", "chat_sync_request", "chat_sync_page", "chat_sync_ack"]) {
    assert.ok(isReconcileFrame({ kind: "chat", payload: { kind } }), kind);
  }
  for (const kind of ["message", "history", "network_tasks_v2", "attachment_chunk"]) {
    assert.ok(!isReconcileFrame({ kind: "chat", payload: { kind } }), kind);
  }
});

test("queue health reports fill, sync frames, oldest age and kind, and self routes", () => {
  const now = Date.now();
  const outbox = { mac: [chat("chat_sync_request", 90, now), chat("message", 10, now)] };
  const peers = [{ node_id: "mac", name: "Lukes-MBP", addrs: ["192.168.1.169:8470", "10.2.0.2:8470", "rfcomm://AA"] }];
  const [mac] = inspectQueues(outbox, peers, now, new Set(["10.2.0.2"]));
  assert.equal(mac.name, "Lukes-MBP");
  assert.equal(mac.queued, 2);
  assert.equal(mac.syncFrames, 1);
  assert.equal(mac.oldestMinutes, 90);
  assert.equal(mac.oldestKind, "chat/chat_sync_request");
  assert.equal(frameKind({ kind: "heartbeat" }), "heartbeat");
  assert.equal(mac.selfRoutes, 1);
  assert.ok(!JSON.stringify(mac).includes("10.2.0.2"), "the report must not carry the saved address");
});

test("blocked interface discovery leaves queue checks available and reports unknown self routes once", (t) => {
  const lookup = t.mock.method(os, "networkInterfaces", () => { throw new Error("restricted 10.2.0.2"); });
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  const peers = [
    { node_id: "phone", addrs: ["rfcomm://AA"] },
    { node_id: "pc", addrs: ["10.2.0.2:8470"] },
    { node_id: "mac", addrs: ["10.2.0.3:8470"] },
  ];
  inspectQueues({}, [peers[0]]);
  assert.equal(lookup.mock.callCount(), 0, "Bluetooth routes need no interface lookup");
  writeFileSync(path.join(dir, "link", "link.json"), JSON.stringify({ peers }));
  writeFileSync(path.join(dir, "link", "outbox.json"), JSON.stringify({ pc: [chat("message", 90, Date.now())] }));
  const report = inspectDurableState(dir);
  assert.equal(lookup.mock.callCount(), 1);
  assert.deepEqual(report.problems, []);
  assert.deepEqual(report.queueHealth.map((queue) => queue.selfRoutes), [0, null, null]);
  assert.equal(report.warnings.filter((warning) => /Network interfaces unavailable/.test(warning)).length, 1);
  assert.match(report.warnings.join("\n"), /oldest waiting 90 min/);
  assert.doesNotMatch(JSON.stringify(report), /10\.2\.0\.|restricted/);
});

test("an old packet is reported with its age and kind, not as stopped delivery, and the queue is untouched", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  try {
    const now = Date.now();
    mkdirSync(path.join(dir, "link"));
    writeFileSync(path.join(dir, "link", "link.json"), JSON.stringify({ enabled: true, name: "PC", peers: [{ node_id: "mac", name: "Mac", addrs: [] }] }));
    writeFileSync(path.join(dir, "link", "outbox.json"), JSON.stringify({
      mac: [chat("chat_sync_request", 120, now), chat("message", 100, now), chat("chat_sync_ack", 5, now)],
    }));
    const report = inspectDurableState(dir);
    assert.deepEqual(report.problems, [], "age alone is not proof that delivery stopped");
    assert.ok(report.warnings.some((w) => /oldest waiting 120 min \(chat\/chat_sync_request\).*over an hour/.test(w)), report.warnings.join("\n"));
    assert.ok(report.warnings.some((w) => /2 chat sync frame\(s\) queued/.test(w)), report.warnings.join("\n"));
    assert.ok(!report.warnings.some((w) => /stale/.test(w)), "a fresh sync frame isn't called stale");

    const before = readFileSync(path.join(dir, "link", "outbox.json"), "utf8");
    inspectDurableState(dir);
    assert.equal(readFileSync(path.join(dir, "link", "outbox.json"), "utf8"), before, "inspection never rewrites the queue");
    assert.ok(!/trimStaleSyncFrames|writeFileSync|renameSync/.test(readFileSync(new URL("../scripts/peer-sync-doctor.mjs", import.meta.url), "utf8")),
      "the doctor has no queue-rewriting path");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a non-map outbox is a problem and cannot supply queue diagnostics", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  writeFileSync(path.join(dir, "link", "link.json"), JSON.stringify({ peers: [{ node_id: "mac" }] }));
  const file = path.join(dir, "link", "outbox.json");
  for (const value of [null, false, 0, "private-marker", [], [[{ kind: "private-marker", timestamp_ms: 1 }]]]) {
    const bytes = JSON.stringify(value);
    writeFileSync(file, bytes);
    const report = inspectDurableState(dir);
    assert.match(report.problems.join(" "), /outbox\.json.*peer queues/);
    assert.equal(report.queued, 0);
    assert.deepEqual(report.queueHealth.map(queue => queue.queued), [0]);
    assert.doesNotMatch(JSON.stringify(report), /private-marker/);
    assert.equal(readFileSync(file, "utf8"), bytes);
  }
});

test("a missing or empty outbox is healthy, while malformed JSON gets one error", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  writeFileSync(path.join(dir, "link", "link.json"), "{}");
  const file = path.join(dir, "link", "outbox.json");
  assert.deepEqual(inspectDurableState(dir).problems, []);
  writeFileSync(file, "{}");
  assert.deepEqual(inspectDurableState(dir).problems, []);
  writeFileSync(file, "{");
  const report = inspectDurableState(dir);
  assert.equal(report.problems.length, 1);
  assert.match(report.problems[0], /outbox\.json is not valid JSON/);
});

function mirrorFixture(t, checkpoint, journal) {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const link = path.join(dir, "link");
  mkdirSync(link);
  writeFileSync(path.join(link, "link.json"), "{}");
  writeFileSync(path.join(link, "mirrors.json"), JSON.stringify(checkpoint));
  if (journal !== undefined) writeFileSync(path.join(link, "mirrors.journal.jsonl"), journal);
  return dir;
}

const header = '{"journal":1,"generation":"current"}\n';
const event = "pending-event:private-marker";

test("a durable pending marker is visible even with an empty outbox and a clean inbox", t => {
  const journal = header + JSON.stringify({ add: { filed: [event] } }) + "\n";
  const dir = mirrorFixture(t, { map: {}, journal: "current" }, journal);
  const report = inspectDurableState(dir);
  assert.equal(report.pendingFilingMarkers, 1);
  assert.equal(report.queued, 0);
  assert.deepEqual(report.problems, []);
  assert.match(report.warnings.join(" "), /1 .*pending.*filing/i);
  const cli = fileURLToPath(new URL("../scripts/peer-sync-doctor.mjs", import.meta.url));
  const text = execFileSync(process.execPath, [cli, "--data", dir], { encoding: "utf8" });
  assert.match(text, /^Peer sync: filing pending/m);
  assert.doesNotMatch(text + JSON.stringify(report), /private-marker|pending-event:|stalled/i);
  assert.equal(readFileSync(path.join(dir, "link", "mirrors.journal.jsonl"), "utf8"), journal);
});

test("checkpoint, replies, legacy writes and settlement follow the mirror set semantics", t => {
  const reply = "pending-reply:ev:private-marker/one";
  const base = { map: {}, filed: [event, "pending:older", "ev:ordinary", event], journal: "current" };
  const add = JSON.stringify({ remove: { filed: ["pending:older"] }, add: { filed: [reply, event] } }) + "\n";
  const settle = JSON.stringify({ remove: { filed: [event, reply] }, add: { filed: ["done"], chat_relayed: [reply] } });
  for (const [journal, count] of [[undefined, 2], [header + add + settle, 2], [header + add + settle + "\n", 0]]) {
    const report = inspectDurableState(mirrorFixture(t, base, journal));
    assert.equal(report.pendingFilingMarkers, count);
    assert.equal(report.stateReadFailed, false);
    assert.deepEqual(report.problems, []);
    assert.doesNotMatch(JSON.stringify(report), /private-marker/);
    if (count === 0) assert.deepEqual(report.warnings, []);
  }
});

test("a folded checkpoint ignores the previous journal, including its damaged lines", t => {
  const stale = header + '{"add":{"filed":["pending:stale"]}}\ninvalid\n';
  for (const checkpoint of [{ map: {} }, { map: {}, journal: "new" }]) {
    const report = inspectDurableState(mirrorFixture(t, checkpoint, stale));
    assert.equal(report.pendingFilingMarkers, 0);
    assert.equal(report.stateReadFailed, false);
    assert.deepEqual(report.problems, []);
  }
});

test("unreadable filing state is unknown and never exposes IDs or a partial count", t => {
  const base = { map: {}, filed: [event], journal: "current" };
  for (const [checkpoint, journal] of [
    [{ ...base, filed: [42] }, header],
    [base, header.replace('"journal":1', '"journal":2')],
    [base, header + '{"add":{"unknown":["private-marker"]}}\n'],
    [base, header + '{"remove":{"filed":"private-marker"}}\n'],
    [base, header + '{"add":{"filed":["private-marker"]}}\n{\n'],
    [base, Buffer.concat([Buffer.from(header + '{"add":{"filed":["'), Buffer.from([0xff]), Buffer.from('"]}}\n')])],
  ]) {
    const report = inspectDurableState(mirrorFixture(t, checkpoint, journal));
    assert.equal(report.pendingFilingMarkers, null);
    assert.equal(report.stateReadFailed, true);
    assert.match(report.problems.join(" "), /filing state.*mirrors\.json.*mirrors\.journal\.jsonl/i);
    assert.doesNotMatch(JSON.stringify(report), /private-marker|pending-event:/);
  }
});

test("the freeze guard can observe a stall before the worker creates a filing marker", t => {
  const dir = mirrorFixture(t, { map: {} });
  const now = Date.now();
  const file = path.join(dir, "stall.log");
  const restart = `${now - 4000} peer sync filing worker stalled with 6 durable packet(s) for 61104 ms; restarting Consilium\n`;
  const cooldown = `${now} peer sync filing worker is stalled with 8 durable packet(s), but Consilium restarted less than 10 min ago\r\n`;
  writeFileSync(file, restart);
  const first = inspectDurableState(dir);
  assert.equal(first.pendingFilingMarkers, 0);
  assert.deepEqual(first.recentFilingStall, { atMs: now - 4000, packets: 6, action: "restart-requested" });
  const bytes = restart + cooldown + `${now} peer sync stopped receiving authenticated traffic; redialing private-marker\n` + restart.trim();
  writeFileSync(file, bytes);
  const report = inspectDurableState(dir);
  assert.deepEqual(report.recentFilingStall, { atMs: now, packets: 8, action: "cooldown" });
  assert.match(report.warnings.join(" "), /cooldown/i);
  assert.doesNotMatch(JSON.stringify(report), /private-marker|redialing/);
  assert.equal(readFileSync(file, "utf8"), bytes);
  assert.deepEqual(report.problems, []);
});

test("stale, future, incomplete and out-of-window guard log entries do not imply a current stall", t => {
  const dir = mirrorFixture(t, { map: {} });
  const now = Date.now();
  const stamp = at => `${at} peer sync filing worker stalled with 2 durable packet(s) for 61000 ms; restarting Consilium`;
  const bytes = [stamp(now), "x".repeat(16384), stamp(now - 60000), stamp(now + 60000), stamp(now)].join("\n");
  writeFileSync(path.join(dir, "stall.log"), bytes);
  const report = inspectDurableState(dir);
  assert.equal(report.recentFilingStall, null);
  assert.deepEqual(report.warnings, []);
});

function inspectInboxFixture(t, contents) {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  writeFileSync(path.join(dir, "link", "link.json"), "{}");
  const file = path.join(dir, "link", "inbox.jsonl");
  writeFileSync(file, contents);
  const report = inspectDurableState(dir);
  assert.deepEqual(readFileSync(file), Buffer.from(contents));
  assert.doesNotMatch(JSON.stringify(report), /private-marker/);
  return report;
}

test("malformed complete inbox lines block compaction even with a separate interrupted tail", t => {
  const report = inspectInboxFixture(t, '{"id":"one"}\r\n \t\r\n{"private-marker":\n{"id":"two"}\n{"id":');
  assert.equal(report.inboxRecords, 2);
  assert.equal(report.invalidInboxRecords, 2);
  assert.equal(report.interruptedInboxTail, true);
  assert.match(report.problems.join("\n"), /1 .*inbox.*compaction/);
  assert.match(report.warnings.join("\n"), /interrupted inbox record/);
});

test("a final newline makes malformed JSON a persistent problem, never a tail warning", t => {
  const report = inspectInboxFixture(t, '{"private-marker":\n');
  assert.equal(report.invalidInboxRecords, 1);
  assert.equal(report.interruptedInboxTail, false);
  assert.equal(report.problems.length, 1);
  assert.deepEqual(report.warnings, []);
});

test("even parseable JSON without a newline is outside the startup replay prefix", t => {
  const report = inspectInboxFixture(t, '{"id":"private-marker"}');
  assert.equal(report.inboxRecords, 0);
  assert.equal(report.invalidInboxRecords, 1);
  assert.equal(report.interruptedInboxTail, true);
  assert.deepEqual(report.problems, []);
  assert.match(report.warnings.join("\n"), /newline/);
});

test("invalid UTF-8 inside a quoted inbox field cannot silently become a replacement character", t => {
  const report = inspectInboxFixture(t, Buffer.concat([
    Buffer.from('{"id":"private-marker'), Buffer.from([0xff]), Buffer.from('"}\n{"id":"café"}\n'),
  ]));
  assert.equal(report.inboxRecords, 1);
  assert.equal(report.invalidInboxRecords, 1);
  assert.equal(report.problems.length, 1);
  assert.deepEqual(report.warnings, []);
});

async function loopback(t, handler) {
  const server = net.createServer(socket => {
    socket.on("error", () => socket.destroy());
    handler(socket);
  });
  await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  return server.address().port;
}

test("the doctor recognizes a split PeerLink greeting without sending a response", async t => {
  const greeting = JSON.stringify({ t: "challenge", nonce: "aB".repeat(16) }) + "\n";
  let received = 0;
  const port = await loopback(t, socket => {
    socket.on("data", bytes => { received += bytes.length; });
    socket.write(greeting.slice(0, 8));
    setImmediate(() => socket.end(greeting.slice(8)));
  });
  assert.equal(await probeListener(port), "peerlink");
  assert.equal(received, 0);
});

test("an occupied port neither passes the check nor triggers a competing launch", async t => {
  for (const greeting of [
    "HTTP/1.1 200 OK\n", '{"t":"challenge","nonce":"short"}\n',
    JSON.stringify({ t: "challenge", nonce: "z".repeat(32) }) + "\n",
    " ".repeat(256) + JSON.stringify({ t: "challenge", nonce: "a".repeat(32) }) + "\n",
    JSON.stringify({ t: "challenge", nonce: "a".repeat(32) }),
  ]) {
    const port = await loopback(t, socket => socket.end(greeting));
    const status = await startIfNeeded({ enabled: true, peerCount: 1 }, { port, platform: "win32", env: {} });
    assert.equal(status.started, false);
    assert.equal(status.attempted, false);
    assert.match(status.detail, /without a valid PeerLink greeting/);
    assert.doesNotMatch(status.detail, /HTTP|nonce/);
  }
});

test("a silent listener times out and the native profile override takes precedence", async t => {
  const port = await loopback(t, () => {});
  assert.equal(await probeListener(port), "occupied");
  assert.equal(defaultDataDir(process.platform, { CONSILIUM_DATA: "isolated", CONSILIUM_DATA_DIR: "other" }),
    path.resolve("isolated"));
});

async function closedPort() {
  const server = net.createServer();
  await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return port;
}

test("repair blocks app lookup when the active filing journal cannot be read", async t => {
  const dir = mirrorFixture(t, { filed: [event], journal: "current" });
  const link = path.join(dir, "link");
  writeFileSync(path.join(link, "link.json"), JSON.stringify({ enabled: true, peers: [{ node_id: "pc" }] }));
  const options = { port: await closedPort(), platform: "win32", env: {} };
  // Simulate the default profile without any installed launch candidates.
  const repair = report => startIfNeeded({ ...report, dataDir: defaultDataDir("win32", {}) }, options);
  assert.match((await repair(inspectDurableState(dir))).detail, /Could not locate/);

  mkdirSync(path.join(link, "mirrors.journal.jsonl"));
  const report = inspectDurableState(dir);
  assert.equal(report.pendingFilingMarkers, null);
  const result = await repair(report);
  assert.equal(result.attempted, false);
  assert.equal(result.started, false);
  assert.match(result.detail, /could not be read/);
});

test("a closed port cannot cause an automatic launch for another profile", async () => {
  const port = await closedPort();
  const repair = await startIfNeeded({ enabled: true, peerCount: 1, dataDir: path.resolve("isolated-profile") },
    { port, platform: "win32", env: {} });
  assert.equal(repair.attempted, false);
  assert.match(repair.detail, /custom profile/);
});

test("repair stops before app lookup for an unreadable or malformed outbox", async t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const link = path.join(dir, "link");
  mkdirSync(link);
  writeFileSync(path.join(link, "link.json"), JSON.stringify({
    enabled: true, node_id: "local", name: "Desktop",
    peers: [{ node_id: "pc", name: "PC", key: "fixture", addrs: [] }],
  }));
  const file = path.join(link, "outbox.json");
  const port = await closedPort();

  // Simulate the default profile. An empty Windows environment has no launch candidates.
  const options = { port, platform: "win32", env: {} };
  const repair = report => startIfNeeded({ ...report, dataDir: defaultDataDir("win32", {}) }, options);
  for (const [bytes, count] of [
    ["[]", 0],
    ['{"pc":null}', 0],
    ['{"pc":[{"id":"private-marker"}],"other":{}}', 1],
    ['{"pc":', 0],
  ]) {
    writeFileSync(file, bytes);
    const report = inspectDurableState(dir);
    assert.equal(report.queued, count);
    assert.match(report.problems.join(" "), /outbox\.json/);
    assert.doesNotMatch(JSON.stringify(report), /private-marker|queued for authenticated retry/);
    const status = await repair(report);
    assert.equal(status.attempted, false);
    assert.equal(status.started, false);
    assert.match(status.detail, /outbox\.json|could not be read/);
    assert.equal(readFileSync(file, "utf8"), bytes);
  }

  // A full but readable queue may need the app to restart and drain it.
  const pc = Array.from({ length: OUTBOX_LIMIT }, (_, seq) => ({
    version: 1, id: String(seq), node_id: "local", timestamp_ms: 1, kind: "chat",
    seq, payload: {}, payload_sha256: "fixture", mac: "fixture",
  }));
  writeFileSync(file, JSON.stringify({ pc }));
  const full = inspectDurableState(dir);
  assert.match(full.problems.join(" "), /new messages/);
  assert.match(full.warnings.join(" "), /queued for authenticated retry/);
  assert.match((await repair(full)).detail, /Could not locate/);
});

test("diagnostics suppress excerpts from malformed link files", t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(path.join(dir, "link"));
  writeFileSync(path.join(dir, "link", "link.json"), '{"name":private-marker}');
  const report = inspectDurableState(dir);
  assert.match(report.problems.join(" "), /not valid JSON/);
  assert.doesNotMatch(JSON.stringify(report), /private-marker/);
});
