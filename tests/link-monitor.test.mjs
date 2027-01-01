import test from "node:test";
import assert from "node:assert/strict";
import { deviceRoute, findDevices, linkHistory, syncDelayed } from "../src/link-monitor.mjs";

const desk = {
  node_id: "node-a", name: "Desk", connected: true, route: "192.168.1.15:8470", local_interface: "Ethernet",
  addrs: ["192.168.1.15:8470"], queued: 0, rejected: 0, last_seen_ms: 10, rtt_ms: 3,
};
const laptop = { ...desk, node_id: "node-b", connected: false, queued: 1, addrs: ["192.168.1.16:8470"], route: null, local_interface: null };
const peers = [desk, laptop];
const status = { peers, sync_pending: 0, sync_oldest_ms: 0 };

test("device search applies the connection filter to name, ID, adapter and saved endpoints", () => {
  assert.deepEqual(findDevices(peers, " DeSk ", "all"), peers);
  assert.deepEqual(findDevices(peers, ".16:", "offline"), [laptop]);
  assert.deepEqual(findDevices(peers, "node-B", "connected"), []);
  assert.deepEqual(findDevices(peers, "ethernet", "connected"), [desk]);
  assert.deepEqual(findDevices(peers, "", "queued"), [laptop]);
  assert.equal(deviceRoute({ ...desk, connected: false }), "Offline");
});

test("stable node IDs prevent false transitions for same-name devices, fluctuating RTT and heartbeats", () => {
  const history = [];
  const next = { peers: [laptop, { ...desk, last_seen_ms: 50, rtt_ms: 0 }] };
  assert.equal(linkHistory(history, status, next, 50), history);
  const changed = { peers: [{ ...laptop, connected: true }, { ...desk, local_interface: "Wi-Fi" }] };
  const events = linkHistory(history, status, changed, 60);
  assert.equal(events.length, 2);
  assert.equal(events[0].node, laptop.node_id);
  assert.match(events[0].message, /Connected/);
  assert.equal(events[1].node, desk.node_id);
  assert.match(events[1].message, /Ethernet.*Wi-Fi/);
});

test("a reconnect shows both active routes, the observation gap and the current outbox", () => {
  const online = { peers: [{ ...desk, git: "private project", activity: ["private chat"] }, laptop] };
  const lost = { ...desk, connected: false, route: null, local_interface: null, queued: 1 };
  const offline = { peers: [lost, laptop] };
  const queued = { peers: [laptop, { ...lost, queued: 3 }] };
  const wifi = { ...desk, route: "192.168.2.15:8470", local_interface: "Wi-Fi", queued: 2 };
  let history = linkHistory([], online, offline, 1_000);
  history = linkHistory(history, offline, queued, 6_000);
  const recovered = { peers: [{ ...laptop, connected: true }, wifi] };
  history = linkHistory(history, queued, recovered, 11_000);
  assert.equal(history[0].message, "Connected · Route unavailable");
  assert.equal(history[1].message,
    "Reconnected · 192.168.1.15:8470 · Ethernet → 192.168.2.15:8470 · Wi-Fi · 10 s since first offline check · Outbox 2");
  assert.equal(history[2].message, "Outbox · 3 → 2");
  assert.doesNotMatch(JSON.stringify(history), /private|delivered|failover/i);
  const drained = linkHistory(history, recovered, { peers: [recovered.peers[0], { ...wifi, queued: 0 }] }, 16_000);
  assert.equal(drained[0].message, "Outbox · 2 → 0");
});

test("reconnection evidence expires on clear, eviction or re-pairing and excludes clock reversals", () => {
  const online = { peers: [desk] };
  const offline = { peers: [{ ...desk, connected: false }] };
  const empty = { peers: [] };
  const lost = linkHistory([], online, offline, 10_000);
  const earlier = linkHistory(lost, offline, online, 5_000);
  assert.equal(earlier[0].message, "Reconnected · 192.168.1.15:8470 · Ethernet · Outbox 0");
  const removed = linkHistory(lost, offline, empty, 15_000);
  const repaired = linkHistory(removed, empty, offline, 20_000);
  let evicted = lost;
  for (let i = 1; i <= 100; i++) {
    evicted = linkHistory(evicted, offline, { peers: [{ ...offline.peers[0], queued: i }] }, 10_000 + i);
  }
  for (const history of [[], repaired, evicted]) {
    assert.equal(linkHistory(history, offline, online, 25_000)[0].message, "Connected · 192.168.1.15:8470 · Ethernet");
  }
});

test("queue and listener warnings track state transitions and ignore stale or absent counters", () => {
  assert.equal(syncDelayed({}), false);
  assert.equal(syncDelayed({ sync_pending: 0, sync_oldest_ms: 25_000 }), false);
  assert.equal(syncDelayed({ sync_pending: 1, sync_oldest_ms: 10_000 }), false);
  const delayed = { ...status, sync_pending: 1, sync_oldest_ms: 10_001, error: "listener unavailable" };
  const history = linkHistory([], status, delayed, 1);
  assert.equal(history.length, 2);
  assert.equal(linkHistory(history, delayed, { ...delayed, sync_oldest_ms: 15_000 }, 2), history);
  const recovered = linkHistory(history, delayed, status, 3);
  assert.deepEqual(recovered.map(({ time }) => time), [3, 3, 1, 1]);
  assert.match(recovered[1].message, /cleared/);
});

test("log retains only bounded changes, excluding message content and unrelated peer metadata", () => {
  const sensitive = { ...desk, activity: ["private"], git: "private", last_rejection: "private", queued: 2, rejected: 1 };
  const history = linkHistory([], status, { peers: [sensitive] }, 1);
  assert.deepEqual(history.map(({ message }) => message), ["Outbox · 0 → 2", "Rejected packets · 0 → 1", "Pairing removed"]);
  assert.ok(!JSON.stringify(history).includes("private"));
  let next = history;
  for (let time = 2; time <= 105; time++) next = linkHistory(next, { peers: [] }, { peers: [desk] }, time);
  assert.equal(next.length, 100);
  assert.equal(next[0].time, 105);
  assert.equal(next[99].time, 6);
});
