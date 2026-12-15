import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  OUTBOX_LIMIT, inspectDurableState, inspectQueues, isStaleReconcileFrame, trimStaleSyncFrames,
} from "../scripts/peer-sync-doctor.mjs";

const chat = (kind, minutesAgo, now) => ({ id: `${kind}-${Math.random()}`, kind: "chat", timestamp_ms: now - minutesAgo * 60000, payload: { kind } });

test("the doctor's queue limit matches the engine's", () => {
  const link = readFileSync(new URL("../src-tauri/src/link.rs", import.meta.url), "utf8");
  assert.match(link, new RegExp(`const OUTBOX_LIMIT: usize = ${OUTBOX_LIMIT};`));
});

test("only chat sync control frames count as stale", () => {
  for (const kind of ["chat_sync_probe", "chat_sync_request", "chat_sync_page", "chat_sync_ack"]) {
    assert.ok(isStaleReconcileFrame({ kind: "chat", payload: { kind } }), kind);
  }
  for (const kind of ["message", "history", "network_tasks_v2", "attachment_chunk"]) {
    assert.ok(!isStaleReconcileFrame({ kind: "chat", payload: { kind } }), kind);
  }
});

test("queue health reports fill, stale frames, age and self routes", () => {
  const now = Date.now();
  const outbox = { mac: [chat("chat_sync_request", 90, now), chat("message", 10, now)] };
  const peers = [{ node_id: "mac", name: "Lukes-MBP", addrs: ["192.168.1.169:8470", "10.2.0.2:8470", "rfcomm://AA"] }];
  const [mac] = inspectQueues(outbox, peers, now, new Set(["10.2.0.2"]));
  assert.equal(mac.name, "Lukes-MBP");
  assert.equal(mac.queued, 2);
  assert.equal(mac.staleSyncFrames, 1);
  assert.equal(mac.oldestMinutes, 90);
  assert.deepEqual(mac.selfRoutes, ["10.2.0.2:8470"]);
});

test("a stuck queue is a problem and the offline trim keeps real messages with a backup", () => {
  const dir = mkdtempSync(path.join(os.tmpdir(), "sync-doctor-"));
  try {
    const now = Date.now();
    mkdirSync(path.join(dir, "link"));
    writeFileSync(path.join(dir, "link", "link.json"), JSON.stringify({ enabled: true, name: "PC", peers: [{ node_id: "mac", name: "Mac", addrs: [] }] }));
    writeFileSync(path.join(dir, "link", "outbox.json"), JSON.stringify({
      mac: [chat("chat_sync_request", 120, now), chat("message", 100, now), chat("chat_sync_ack", 5, now)],
    }));
    const report = inspectDurableState(dir);
    assert.ok(report.problems.some((problem) => /over an hour/.test(problem)), report.problems.join("\n"));
    assert.ok(report.warnings.some((warning) => /2 stale chat sync frame/.test(warning)), report.warnings.join("\n"));

    const trimmed = trimStaleSyncFrames(dir, now);
    assert.equal(trimmed.removed, 2);
    const kept = JSON.parse(readFileSync(path.join(dir, "link", "outbox.json"), "utf8")).mac;
    assert.deepEqual(kept.map((packet) => packet.payload.kind), ["message"]);
    assert.equal(JSON.parse(readFileSync(trimmed.backup, "utf8")).mac.length, 3, "the backup is the untouched queue");
    assert.equal(trimStaleSyncFrames(dir, now + 1).removed, 0);
    assert.equal(readdirSync(path.join(dir, "link")).filter((name) => name.endsWith(".tmp")).length, 0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
