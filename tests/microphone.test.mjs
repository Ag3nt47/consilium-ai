import test from "node:test";
import assert from "node:assert/strict";
import { createMicrophoneHub } from "../src/microphone.mjs";

function fixture({ waiting = false, failContext = false } = {}) {
  const counts = { requests: 0, stops: 0, closes: 0 };
  const stream = { getTracks: () => [{ stop() { counts.stops++; } }] };
  let grant;
  const permission = waiting
    ? new Promise((resolve) => { grant = resolve; })
    : Promise.resolve(stream);
  const analyser = { disconnect() {} };
  const context = {
    state: "running",
    createAnalyser: () => analyser,
    createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
    close: async () => { counts.closes++; },
  };
  const hub = createMicrophoneHub({
    getUserMedia: () => { counts.requests++; return permission; },
    createContext: () => {
      if (failContext) throw new Error("Audio setup failed");
      return context;
    },
  });
  return { hub, counts, stream, grant };
}

test("concurrent consumers share one capture until the final release", async () => {
  const { hub, counts } = fixture();
  const notifications = [];
  const unsubscribe = hub.subscribe((capture) => notifications.push(capture));
  assert.equal(counts.requests, 0, "observing must not request microphone access");
  const [first, second] = await Promise.all([hub.acquire(), hub.acquire()]);
  assert.equal(counts.requests, 1);
  assert.equal(first.stream, second.stream);
  assert.equal(first.analyser, second.analyser);
  first.release();
  assert.equal(counts.stops, 0);
  second.release();
  second.release();
  assert.equal(counts.stops, 1);
  assert.equal(counts.closes, 1);
  assert.equal(hub.getCurrent(), null);
  assert.equal(notifications.length, 3);
  assert.equal(notifications[0], null);
  assert.equal(notifications[2], null);
  unsubscribe();
});

test("cancelling pending permission releases audio granted later", async () => {
  const { hub, counts, stream, grant } = fixture({ waiting: true });
  const controller = new AbortController();
  const pending = hub.acquire(controller.signal);
  controller.abort();
  await assert.rejects(pending, { name: "AbortError" });
  grant(stream);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(hub.getCurrent(), null);
  assert.equal(counts.stops, 1);
  assert.equal(counts.closes, 1);
});

test("aborting one active consumer preserves the other consumer", async () => {
  const { hub, counts } = fixture();
  const controller = new AbortController();
  const first = await hub.acquire(controller.signal);
  const second = await hub.acquire();
  controller.abort();
  first.release();
  assert.equal(counts.stops, 0);
  assert.ok(hub.getCurrent());
  second.release();
  assert.equal(counts.stops, 1);
});

test("audio setup failure stops the acquired microphone", async () => {
  const { hub, counts } = fixture({ failContext: true });
  await assert.rejects(hub.acquire(), /Audio setup failed/);
  assert.equal(counts.stops, 1);
  assert.equal(hub.getCurrent(), null);
});

test("permission failure allows a subsequent acquisition", async () => {
  let requests = 0;
  let stops = 0;
  const hub = createMicrophoneHub({
    getUserMedia: async () => {
      if (++requests === 1) throw new Error("Permission denied");
      return { getTracks: () => [{ stop() { stops++; } }] };
    },
    createContext: () => ({
      state: "running",
      createAnalyser: () => ({ disconnect() {} }),
      createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
      close: async () => {},
    }),
  });
  await assert.rejects(hub.acquire(), /Permission denied/);
  const capture = await hub.acquire();
  assert.equal(requests, 2);
  capture.release();
  assert.equal(stops, 1);
});