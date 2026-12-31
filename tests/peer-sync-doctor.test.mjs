import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  OUTBOX_LIMIT, frameKind, inspectDurableState, inspectQueues, isReconcileFrame,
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
