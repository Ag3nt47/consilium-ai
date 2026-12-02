import test from "node:test";
import assert from "node:assert/strict";
import { createMediaPlaybackHub, measuredPlayback } from "../src/media-playback-spectrum.mjs";

function fixture(options = {}) {
  let now = 0, sequence = 0, resume;
  const timers = new Map(), contexts = [], snapshots = [];
  const schedule = (fn, ms, interval = 0) => {
    const id = ++sequence; timers.set(id, { fn, at: now + ms, interval }); return id;
  };
  const clear = (id) => timers.delete(id);
  class Node {
    constructor(name) { this.name = name; this.outputs = new Set(); this.disconnected = 0; }
    connect(target) {
      if (options.connectFails) throw new Error("connection rejected");
      this.outputs.add(target); return target;
    }
    disconnect() { this.outputs.clear(); this.disconnected++; }
  }
  class Context {
    constructor() {
      this.state = "suspended"; this.sampleRate = 44100; this.closed = 0;
      this.destination = new Node("destination"); this.sources = []; contexts.push(this);
    }
    get currentTime() { return options.frozen || this.freeze ? 0 : now / 1000; }
    resume() {
      if (options.resumeThrows) throw new Error("resume threw");
      if (options.resumeRejects) return Promise.reject(new Error("resume rejected"));
      this.state = "running";
      return options.pending ? new Promise(resolve => { resume = resolve; }) : Promise.resolve();
    }
    createAnalyser() {
      const node = new Node("analyser"); node.fftSize = 2048;
      Object.defineProperty(node, "frequencyBinCount", { get: () => node.fftSize / 2 });
      node.getFloatFrequencyData = data => { data.fill(-Infinity); data[40] = -6; };
      node.getFloatTimeDomainData = data => data.fill(0.5);
      this.analyser = node; return node;
    }
    createMediaElementSource(audio) {
      const source = new Node("element"); source.audio = audio; this.sources.push(source); return source;
    }
    addEventListener() {}
    removeEventListener() {}
    close() { this.closed++; this.state = "closed"; return Promise.resolve(); }
  }
  function element() {
    const listeners = new Map();
    return {
      paused: true, ended: false, muted: false, volume: 1,
      addEventListener(name, fn) { if (!listeners.has(name)) listeners.set(name, new Set()); listeners.get(name).add(fn); },
      removeEventListener(name, fn) { listeners.get(name)?.delete(fn); },
      emit(name) {
        if (name === "playing") this.paused = false;
        if (name === "pause") this.paused = true;
        if (name === "ended") this.ended = true;
        for (const fn of listeners.get(name) ?? []) fn();
      },
    };
  }
  const hub = createMediaPlaybackHub({ createContext: () => new Context(), later: schedule, cancelLater: clear,
    repeat: (fn, ms) => schedule(fn, ms, ms), cancelRepeat: clear, now: () => now });
  const unsubscribe = hub.subscribe(value => snapshots.push(value));
  async function advance(ms) {
    const end = now + ms;
    for (let n = 0; n < 10000; n++) {
      for (let i = 0; i < 30; i++) await Promise.resolve();
      const next = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
      if (!next || next[1].at > end) { now = end; break; }
      const [id, timer] = next; now = timer.at; timers.delete(id);
      if (timer.interval) timers.set(id, { ...timer, at: now + timer.interval });
      timer.fn();
    }
    for (let i = 0; i < 30; i++) await Promise.resolve();
  }
  return { hub, contexts, snapshots, element, advance, timers, unsubscribe, resolveResume: () => resume?.() };
}

test("measures the exact element through a connected output graph; unmount does not mute it", async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  assert.equal(f.contexts[0].sources.length, 0, "no reroute before a healthy advancing clock");
  await f.advance(60); assert.equal(await owner.ready, true);
  const context = f.contexts[0], source = context.sources[0];
  assert.equal(source.audio, audio);
  assert.deepEqual([...source.outputs], [context.analyser]);
  assert.deepEqual([...context.analyser.outputs], [context.destination]);
  audio.emit("playing"); await f.advance(100);
  const measured = f.snapshots.at(-1);
  assert.equal(measured.bands.length, 24);
  assert.ok(measured.bands.some(value => value > 0.5));
  assert.equal(measured.peak, 0.5);
  assert.equal(audio.volume, 1); assert.equal(audio.muted, false);
  f.unsubscribe(); await f.advance(100);
  assert.equal(context.closed, 0);
  assert.equal(source.outputs.has(context.analyser), true);
  assert.equal(context.analyser.outputs.has(context.destination), true);
  owner.close(); assert.equal(context.closed, 1); assert.equal(source.outputs.size, 0);
  assert.equal(f.timers.size, 0);
});

test("pause and mute clear measured levels without changing or disconnecting playback", async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  await f.advance(60); await owner.ready; audio.emit("playing"); await f.advance(100);
  audio.emit("pause"); assert.equal(f.snapshots.at(-1).peak, 0);
  assert.ok(f.snapshots.at(-1).bands.every(value => value === 0));
  assert.equal(f.contexts[0].closed, 0);
  audio.emit("playing"); await f.advance(100); assert.equal(f.snapshots.at(-1).peak, 0.5);
  audio.muted = true; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.muted = false; audio.volume = 0; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.volume = 1; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0.5);
  owner.close(); assert.equal(f.timers.size, 0);
});

test("a newer owner cannot be cleared by an older end, close, or callback", async () => {
  const f = fixture(), a = f.element(), first = f.hub.observe(a);
  await f.advance(60); await first.ready; a.emit("playing");
  const b = f.element(), second = f.hub.observe(b);
  await f.advance(60); await second.ready; b.emit("playing"); await f.advance(60);
  assert.equal(f.contexts[0].closed, 0, "a different owner does not close audible older output");
  a.emit("ended"); first.close(); a.emit("playing"); await f.advance(60);
  assert.equal(f.snapshots.at(-1).peak, 0.5);
  assert.equal(f.contexts[0].closed, 1); assert.equal(f.contexts[1].closed, 0);
  b.emit("ended"); assert.equal(f.snapshots.at(-1), null);
  assert.equal(f.contexts[1].closed, 1); second.close(); assert.equal(f.timers.size, 0);
});

for (const [name, options] of [
  ["rejected resume", { resumeRejects: true }], ["thrown resume", { resumeThrows: true }],
  ["never-resolved resume", { pending: true }], ["frozen clock", { frozen: true }],
]) test(`${name} fails before rerouting and releases every startup timer`, async () => {
  const f = fixture(options), owner = f.hub.observe(f.element());
  await f.advance(1600); assert.equal(await owner.ready, false);
  assert.equal(f.contexts[0].sources.length, 0);
  assert.equal(f.contexts[0].closed, 1);
  assert.equal(f.snapshots.at(-1).state, "unavailable");
  owner.close(); f.resolveResume(); await f.advance(100);
  assert.equal(f.contexts[0].sources.length, 0); assert.equal(f.timers.size, 0);
});

test("cancel while resume is pending never creates a late output graph", async () => {
  const f = fixture({ pending: true }), owner = f.hub.observe(f.element());
  owner.close(); assert.equal(await owner.ready, false);
  f.resolveResume(); await f.advance(2000);
  assert.equal(f.contexts[0].sources.length, 0); assert.equal(f.contexts[0].closed, 1);
  assert.equal(f.snapshots.at(-1), null); assert.equal(f.timers.size, 0);
});

test("graph connection errors release the committed element before its owner recreates plain playback", async () => {
  const f = fixture({ connectFails: true }), owner = f.hub.observe(f.element());
  await f.advance(60); assert.equal(await owner.ready, false);
  assert.equal(f.contexts[0].sources.length, 1); assert.equal(f.contexts[0].closed, 1);
  assert.equal(f.contexts[0].sources[0].outputs.size, 0);
  assert.equal(f.snapshots.at(-1).state, "unavailable"); owner.close(); assert.equal(f.timers.size, 0);
});

test("a stalled live clock cannot keep displaying old positive measurements", async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  await f.advance(60); await owner.ready; audio.emit("playing"); await f.advance(100);
  f.contexts[0].freeze = true; await f.advance(400);
  assert.equal(f.snapshots.at(-1).state, "unavailable"); assert.equal(f.snapshots.at(-1).peak, 0);
  assert.equal(f.contexts[0].closed, 0, "measurement failure does not disconnect active output"); owner.close();
});

test("real media measurements take precedence, including silent/unavailable states; SAPI falls back to native", () => {
  const native = { state: "running", bands: [1], peak: 0.8 };
  const media = { state: "running", bands: new Array(24).fill(0), peak: 0 };
  assert.equal(measuredPlayback(native, media), media);
  const unavailable = { ...media, state: "unavailable" };
  assert.equal(measuredPlayback(native, unavailable), unavailable);
  assert.equal(measuredPlayback(native, null), native);
});
