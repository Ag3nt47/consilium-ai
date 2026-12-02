import test from "node:test";
import assert from "node:assert/strict";
import { createMicrophoneHub, fillSpectrumBands } from "../src/microphone.mjs";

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
function recoveryFixture() {
  const tracks = [], contexts = [];
  const hub = createMicrophoneHub({
    getUserMedia: async () => {
      const track = new EventTarget();
      track.readyState = "live";
      track.stops = 0;
      track.stop = () => { track.readyState = "ended"; track.stops++; };
      track.end = () => {
        track.readyState = "ended";
        track.dispatchEvent(new Event("ended"));
      };
      tracks.push(track);
      return { getTracks: () => [track] };
    },
    createContext: () => {
      const context = {
        state: "running",
        closes: 0,
        createAnalyser: () => ({ disconnect() {} }),
        createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
        close: async () => { context.closes++; context.state = "closed"; },
      };
      contexts.push(context);
      return context;
    },
  });
  return { hub, tracks, contexts };
}

test("external capture end invalidates the published snapshot and cleans resources", async () => {
  const { hub, tracks, contexts } = recoveryFixture();
  const snapshots = [];
  const unsubscribe = hub.subscribe((capture) => snapshots.push(capture));
  const old = await hub.acquire();
  tracks[0].end();
  assert.equal(hub.getCurrent(), null);
  assert.equal(snapshots.at(-1), null);
  assert.equal(contexts[0].closes, 1);
  old.release();
  unsubscribe();
});

test("old unreleased generation cannot keep a replacement capture alive", async () => {
  const { hub, tracks } = recoveryFixture();
  const old = await hub.acquire();
  tracks[0].end();
  const fresh = await hub.acquire();
  assert.equal(tracks.length, 2, "fresh acquire must request a new stream");
  assert.equal(fresh.stream.getTracks()[0].readyState, "live");
  fresh.release();
  assert.equal(tracks[1].stops, 1, "old holder cannot retain fresh hardware");
  assert.equal(hub.getCurrent(), null);
  old.release();
  assert.equal(tracks[1].stops, 1);
});

test("releasing an old generation cannot close an active replacement", async () => {
  const { hub, tracks } = recoveryFixture();
  const old = await hub.acquire();
  tracks[0].end();
  const fresh = await hub.acquire();
  assert.equal(tracks.length, 2);
  old.release();
  assert.equal(tracks[1].stops, 0);
  assert.equal(hub.getCurrent().stream, fresh.stream);
  fresh.release();
  assert.equal(tracks[1].stops, 1);
});

test("capture ending during notification cannot resolve a dead lease", async () => {
  const { hub } = recoveryFixture();
  let ended = false;
  const unsubscribe = hub.subscribe((capture) => {
    if (capture && !ended) {
      ended = true;
      capture.stream.getTracks()[0].end();
    }
  });
  await assert.rejects(hub.acquire(), { name: "NotReadableError" });
  assert.equal(hub.getCurrent(), null);
  unsubscribe();
});

test("spectrum covers speech and the highest FFT bin", () => {
  for (const bin of [64, 511]) {
    const frequencies = new Uint8Array(512);
    frequencies[bin] = 255;
    const levels = new Uint8Array(24);
    fillSpectrumBands(frequencies, levels);
    assert.equal(Math.max(...levels), 255, `FFT bin ${bin} must contribute`);
    assert.equal([...levels].filter((level) => level > 0).length, 1);
  }
});

test("spectrum leaves no gaps between the display bands", () => {
  for (let bin = 0; bin < 512; bin++) {
    const frequencies = new Uint8Array(512);
    frequencies[bin] = 173;
    const levels = new Uint8Array(24);
    fillSpectrumBands(frequencies, levels);
    assert.equal([...levels].reduce((sum, level) => sum + level, 0), 173, `FFT bin ${bin} must appear exactly once`);
  }
});

test("spectrum keeps each band's peak and resets to silence", () => {
  const levels = new Uint8Array(4);
  fillSpectrumBands(Uint8Array.from([1, 10, 5, 8, 3, 2, 11, 4]), levels);
  assert.deepEqual([...levels], [10, 8, 3, 11]);
  fillSpectrumBands(new Uint8Array(8), levels);
  assert.deepEqual([...levels], [0, 0, 0, 0]);
  levels.fill(255);
  fillSpectrumBands(new Uint8Array(), levels);
  assert.deepEqual([...levels], [0, 0, 0, 0]);
});

test("spectrum handles fewer FFT bins than display bands", () => {
  const levels = new Uint8Array(4);
  fillSpectrumBands(Uint8Array.from([17, 91]), levels);
  assert.deepEqual([...levels], [17, 17, 91, 91]);
  fillSpectrumBands(Uint8Array.from([17]), new Uint8Array());
});
