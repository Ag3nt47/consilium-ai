import test from "node:test";
import assert from "node:assert/strict";
import { deviceMatches, linkSummary, updateLinkHistory } from "../src/device-manager.mjs";

const mac = {
  node_id: "n1", name: "Studio", route: "10.0.0.4:8470", local_interface: "Ethernet",
  connected: true, queued: 0, addrs: ["10.0.0.5:8470"], activity: ["private chat title"], git: "private folder",
};
const pc = { ...mac, node_id: "n2", connected: false, route: null, local_interface: null, queued: 3 };
const status = { enabled: true, node_id: "here", name: "Office", peers: [mac, pc] };
const changed = (updates) => ({ ...status, peers: [{ ...mac, ...updates }, pc] });

test("device search combines status, queue, adapter, ID and saved or active addresses", () => {
  for (const query of [" STUDIO ", "eth", "N1", "0.4:8470", "0.5:8470"]) {
    assert.ok(deviceMatches(mac, "online", query));
  }
  assert.ok(deviceMatches(pc, "offline", "studio"));
  assert.ok(deviceMatches(pc, "queued", "N2"));
  assert.ok(!deviceMatches(pc, "online", ""));
  assert.ok(!deviceMatches(mac, "queued", ""));
  assert.ok(!deviceMatches(mac, "all", "private"));
});

test("incoming backlog and unacknowledged packets on offline computers are separate", () => {
  assert.deepEqual(linkSummary(status), { online: 1, incoming: 0, outgoing: 3, delayed: false });
  const pending = { ...status, sync_pending: 4, sync_oldest_ms: 10_000 };
  assert.equal(linkSummary(pending).delayed, false);
  assert.equal(linkSummary({ ...pending, sync_oldest_ms: 10_001 }).delayed, true);
  assert.equal(linkSummary({ ...pending, sync_oldest_ms: 30_000, sync_pending: 0 }).delayed, false);
});

test("LAN activity ignores reordering, first snapshot, latency noise and private activity", () => {
  assert.deepEqual(updateLinkHistory([], null, status, 1), []);
  const same = { ...status, peers: [pc, { ...mac, rtt_ms: 42, last_seen_ms: 25, activity: [] }] };
  assert.deepEqual(updateLinkHistory([], status, same, 2), []);
  const next = changed({ route: "new", rejected: 1, last_rejection: "clock", queued: 2 });
  const events = updateLinkHistory([], status, next, 3);
  assert.deepEqual(events.map(({ message }) => message),
    ["Route changed to new · Ethernet", "2 outgoing queued", "Packet rejected · clock"]);
  assert.ok(events.every(({ time, device }) => time === 3 && device === "Studio · n1"));
  assert.doesNotMatch(JSON.stringify(events), /private/);
  assert.deepEqual(updateLinkHistory(events, next, next, 4), events);
});

test("connection and pairing changes follow IDs even when computer names match", () => {
  const next = changed({ connected: false, route: null });
  assert.deepEqual(updateLinkHistory([], status, next, 4).map((entry) => entry.message), ["Disconnected"]);
  const replaced = { ...status, peers: [mac, { ...pc, node_id: "n3" }] };
  assert.deepEqual(updateLinkHistory([], status, replaced, 5).map(({ device, message }) => [device, message]),
    [["Studio · n3", "Paired"], ["Studio · n2", "Unpaired"]]);
});

test("activity stays bounded, newest first, and resets when sync stops or local identity changes", () => {
  const waiting = { ...status, sync_pending: 1, sync_oldest_ms: 12_000 };
  let history = [];
  for (let i = 0; i < 60; i++) {
    history = i % 2 ? updateLinkHistory(history, waiting, status, i) : updateLinkHistory(history, status, waiting, i);
  }
  assert.equal(history.length, 40);
  assert.equal(history[0].time, 59);
  assert.equal(history[0].message, "Incoming sync delay cleared");
  assert.deepEqual(updateLinkHistory(history, status, { ...status, enabled: false }, 60), []);
  assert.deepEqual(updateLinkHistory(history, status, { ...status, node_id: "new" }, 61), []);
});
