import test from "node:test";
import assert from "node:assert/strict";
import { watchPlaybackSpectrum } from "../src/playback-spectrum.mjs";

const flush = () => new Promise((resolve) => setImmediate(resolve));
const lease = (leaseId) => ({ leaseId, bandCount: 24, sampleRate: 44100, source: "app-process-tree" });
const frame = (leaseId, peak = 0.4) => ({ leaseId, state: "running", bands: [peak, ...new Array(23).fill(0)], peak });

function transport() {
  let deliver;
  let receive;
  const actions = [];
  const snapshots = [];
  const close = watchPlaybackSpectrum({
    async listen(handler) {
      actions.push("listen");
      receive = handler;
      return () => actions.push("unlisten");
    },
    start() {
      actions.push("start");
      return new Promise((resolve) => { deliver = resolve; });
    },
    async stop(id) { actions.push(`stop ${id}`); },
  }, (snapshot) => snapshots.push(snapshot));
  return { close, actions, snapshots, receive: (event) => receive(event), deliver: (value) => deliver(value) };
}

test("subscribes first and applies only valid frames for the returned lease", async () => {
  const w = transport();
  await flush();
  assert.deepEqual(w.actions, ["listen", "start"]);
  w.receive(frame("old", 0.9));
  w.receive(frame("current", 1.4));
  w.deliver(lease("current"));
  await flush();
  assert.equal(w.snapshots.at(-1).peak, 1);
  assert.equal(w.snapshots.at(-1).bands[0], 1);
  w.receive(frame("old", 0.8));
  w.receive({ ...frame("current"), bands: [Infinity] });
  assert.equal(w.snapshots.length, 2);
  w.receive(frame("current", 0));
  assert.equal(w.snapshots.at(-1).peak, 0);
  assert.ok(w.snapshots.at(-1).bands.every((band) => band === 0));
  w.close();
  await flush();
  assert.deepEqual(w.actions, ["listen", "start", "unlisten", "stop current"]);
});

test("an early terminal event clears the meter and cannot be replaced by a stale frame", async () => {
  const w = transport();
  await flush();
  w.receive({ leaseId: "current", state: "error" });
  w.receive(frame("current"));
  w.deliver(lease("current"));
  await flush();
  assert.deepEqual(w.snapshots.map(({ state }) => state), ["waiting", "unavailable"]);
  assert.equal(w.snapshots.at(-1).peak, 0);
  assert.deepEqual(w.actions, ["listen", "start", "unlisten", "stop current"]);
  w.close();
});

test("a session disposed while start is pending stops the late lease", async () => {
  const w = transport();
  await flush();
  w.close();
  w.deliver(lease("late"));
  w.receive(frame("late"));
  await flush();
  assert.deepEqual(w.actions, ["listen", "start", "unlisten", "stop late"]);
  assert.deepEqual(w.snapshots.map(({ state }) => state), ["waiting"]);
});

test("a late listener is released without starting a native capture", async () => {
  let registered;
  let started = false;
  let removed = false;
  const close = watchPlaybackSpectrum({
    listen: () => new Promise((resolve) => { registered = resolve; }),
    async start() { started = true; },
    async stop() { throw new Error("No lease to release"); },
  }, () => {});
  close();
  registered(() => { removed = true; });
  await flush();
  assert.equal(started, false);
  assert.equal(removed, true);
});

test("a rejected start makes the meter unavailable and releases the listener", async () => {
  const actions = [];
  const snapshots = [];
  watchPlaybackSpectrum({
    async listen() {
      actions.push("listen");
      return () => actions.push("unlisten");
    },
    async start() {
      actions.push("start");
      throw new Error("unsupported");
    },
    async stop() {
      actions.push("unexpected stop");
    },
  }, (snapshot) => snapshots.push(snapshot));
  await flush();
  assert.deepEqual(actions, ["listen", "start", "unlisten"]);
  assert.deepEqual(snapshots.map(({ state }) => state), ["waiting", "unavailable"]);
  assert.equal(snapshots.at(-1).peak, 0);
  assert.ok(snapshots.at(-1).bands.every((band) => band === 0));
});

test("an incompatible native lease is stopped before the meter falls back", async () => {
  const actions = [];
  const snapshots = [];
  watchPlaybackSpectrum({
    async listen() {
      actions.push("listen");
      return () => actions.push("unlisten");
    },
    async start() {
      actions.push("start");
      return { ...lease("wrong-shape"), bandCount: 12 };
    },
    async stop(id) {
      actions.push(`stop ${id}`);
    },
  }, (snapshot) => snapshots.push(snapshot));
  await flush();
  assert.deepEqual(actions, ["listen", "start", "unlisten", "stop wrong-shape"]);
  assert.deepEqual(snapshots.map(({ state }) => state), ["waiting", "unavailable"]);
});
