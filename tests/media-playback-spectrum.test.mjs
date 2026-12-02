import test from "node:test";
import assert from "node:assert/strict";
import { createMediaPlaybackHub, measuredPlayback } from "../src/media-playback-spectrum.mjs";

function fixture(options = {}) {
  let now = 0, sequence = 0, resume;
  const timers = new Map(), contexts = [], snapshots = [], elements = [];
  const schedule = (fn, ms, interval = 0) => {
    const id = ++sequence; timers.set(id, { fn, at: now + ms, interval }); return id;
  };
  const clear = id => timers.delete(id);
  function emitter() {
    const listeners = new Map();
    return {
      addEventListener(name, fn) { if (!listeners.has(name)) listeners.set(name, new Set()); listeners.get(name).add(fn); },
      removeEventListener(name, fn) { listeners.get(name)?.delete(fn); },
      dispatch(name, event) { for (const fn of listeners.get(name) ?? []) fn(event); },
    };
  }
  const track = () => ({ readyState: "live", stops: 0, stop() { this.readyState = "ended"; this.stops++; } });
  class Node {
    constructor(name) { this.name = name; this.outputs = new Set(); }
    connect(target) { if (options.connectFails) throw new Error("connection rejected"); this.outputs.add(target); return target; }
    disconnect() { this.outputs.clear(); }
  }
  class Context {
    constructor() {
      this.state = "suspended"; this.sampleRate = 44100; this.closed = 0;
      this.destination = new Node("destination"); this.sources = []; contexts.push(this);
      Object.assign(this, emitter());
    }
    get currentTime() { return options.frozen || this.freeze || this.state !== "running" ? 0 : now / 1000; }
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
    createGain() { const node = new Node("gain"); node.gain = { value: 1 }; this.gain = node; return node; }
    createMediaElementSource() { assert.fail("Analysis must never reroute the original Audio element"); }
    createMediaStreamSource(stream) { const source = new Node("captured-stream"); source.stream = stream; this.sources.push(source); return source; }
    close() { this.closed++; this.state = "closed"; return Promise.resolve(); }
  }
  function element() {
    const tracks = options.lateTracks ? [] : [track()];
    const stream = Object.assign(emitter(), {
      getTracks: () => tracks, getAudioTracks: () => tracks,
      addTrack(value) { tracks.push(value); this.dispatch("addtrack", { track: value }); },
    });
    const audio = Object.assign(emitter(), {
      paused: true, ended: false, muted: false, volume: 1, currentTime: 0,
      readyState: options.lateMetadata ? 0 : 4, stream,
      captureStream: options.unsupported ? undefined : () => stream,
      emit(name) {
        if (name === "playing") this.paused = false;
        if (name === "pause") this.paused = true;
        if (name === "ended") this.ended = true;
        if (name === "loadedmetadata") this.readyState = 4;
        this.dispatch(name);
      },
    });
    elements.push(audio); return audio;
  }
  const hub = createMediaPlaybackHub({ createContext: () => new Context(), later: schedule, cancelLater: clear,
    repeat: (fn, ms) => schedule(fn, ms, ms), cancelRepeat: clear, now: () => now });
  const unsubscribe = hub.subscribe(value => snapshots.push(value));
  function moveClock(value) {
    for (const audio of elements) if (!audio.paused && !audio.ended) audio.currentTime += (value - now) / 1000;
    now = value;
  }
  async function advance(ms) {
    const end = now + ms;
    for (let n = 0; n < 10000; n++) {
      for (let i = 0; i < 30; i++) await Promise.resolve();
      const next = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
      if (!next || next[1].at > end) { moveClock(end); break; }
      const [id, timer] = next; moveClock(timer.at); timers.delete(id);
      if (timer.interval) timers.set(id, { ...timer, at: now + timer.interval });
      timer.fn();
    }
    for (let i = 0; i < 30; i++) await Promise.resolve();
  }
  return { hub, contexts, snapshots, element, track, advance, timers, unsubscribe, resolveResume: () => resume?.() };
}

test("only a captured copy reaches the analyser and a zero-gain duplicate output", async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); await f.advance(100); assert.equal(await owner.ready, true);
  const context = f.contexts[0], source = context.sources[0];
  assert.equal(source.stream, audio.stream);
  assert.deepEqual([...source.outputs], [context.analyser]);
  assert.deepEqual([...context.analyser.outputs], [context.gain]);
  assert.deepEqual([...context.gain.outputs], [context.destination]);
  assert.equal(context.gain.gain.value, 0, "never duplicate the element's audible playback");
  assert.equal(f.snapshots.at(-1).bands.length, 24);
  assert.ok(f.snapshots.at(-1).bands.some(value => value > 0.5));
  assert.equal(f.snapshots.at(-1).peak, 0.5);
  f.unsubscribe(); await f.advance(100); assert.equal(context.closed, 0);
  const before = audio.currentTime; owner.close(); await f.advance(100);
  assert.ok(audio.currentTime > before, "closing analysis cannot stop original media");
  assert.equal(audio.paused, false); assert.equal(audio.volume, 1); assert.equal(audio.muted, false);
  assert.equal(context.closed, 1); assert.equal(audio.stream.getTracks()[0].stops, 1);
  assert.equal(f.timers.size, 0);
});

test("metadata and addtrack may arrive after original playback has already begun", async () => {
  const f = fixture({ lateMetadata: true, lateTracks: true }), audio = f.element(), owner = f.hub.observe(audio);
  assert.equal(f.contexts.length, 0);
  audio.emit("playing"); await f.advance(300);
  assert.ok(audio.currentTime >= 0.3); assert.equal(f.contexts.length, 0);
  audio.emit("loadedmetadata"); audio.stream.addTrack(f.track());
  await f.advance(100); assert.equal(await owner.ready, true); assert.equal(f.snapshots.at(-1).peak, 0.5);
  owner.close(); assert.equal(f.timers.size, 0);
});

test("pausing before tracks are ready does not expire analysis before the user resumes", async () => {
  const f = fixture({ lateMetadata: true, lateTracks: true }), audio = f.element(), owner = f.hub.observe(audio);
  await f.advance(5000); assert.equal(f.timers.size, 0);
  audio.emit("playing"); audio.stream.addTrack(f.track()); await f.advance(100);
  assert.equal(await owner.ready, true); owner.close();
});

for (const state of ["suspended", "frozen"]) test(`a live ${state} analysis context cannot freeze the original Audio`, async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); await f.advance(200); await owner.ready;
  assert.equal(f.snapshots.at(-1).peak, 0.5);
  const before = audio.currentTime;
  if (state === "suspended") { f.contexts[0].state = "suspended"; f.contexts[0].dispatch("statechange"); }
  else f.contexts[0].freeze = true;
  await f.advance(3000);
  assert.ok(audio.currentTime >= before + 2.9);
  assert.equal(audio.paused, false); assert.equal(audio.ended, false);
  assert.equal(f.snapshots.at(-1).state, "unavailable"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.emit("ended"); assert.equal(f.snapshots.at(-1), null); assert.equal(f.timers.size, 0);
});

test("pause and mute clear measured levels without changing the original output", async () => {
  const f = fixture(), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); await f.advance(100); await owner.ready;
  audio.emit("pause"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.emit("playing"); await f.advance(100); assert.equal(f.snapshots.at(-1).peak, 0.5);
  audio.muted = true; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.muted = false; audio.volume = 0; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0);
  audio.volume = 0.5; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0.25);
  audio.volume = 1; audio.emit("volumechange"); assert.equal(f.snapshots.at(-1).peak, 0.5);
  owner.close(); assert.equal(f.timers.size, 0);
});

test("an older owner cannot clear newer measurements or stop its captured tracks", async () => {
  const f = fixture(), a = f.element(), first = f.hub.observe(a);
  a.emit("playing"); await f.advance(100); await first.ready;
  const b = f.element(), second = f.hub.observe(b); b.emit("playing");
  await f.advance(100); await second.ready;
  a.emit("ended"); first.close(); a.emit("playing"); await f.advance(100);
  assert.equal(f.snapshots.at(-1).peak, 0.5);
  assert.equal(a.stream.getTracks()[0].stops, 1); assert.equal(b.stream.getTracks()[0].stops, 0);
  second.close(); assert.equal(f.snapshots.at(-1), null); assert.equal(f.timers.size, 0);
});

for (const [name, options] of [
  ["rejected resume", { resumeRejects: true }], ["thrown resume", { resumeThrows: true }],
  ["never-resolved resume", { pending: true }], ["frozen clock", { frozen: true }],
  ["connection failure", { connectFails: true }], ["unsupported captureStream", { unsupported: true }],
]) test(`${name} leaves the same original element playing`, async () => {
  const f = fixture(options), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); await f.advance(2000); assert.equal(await owner.ready, false);
  assert.ok(audio.currentTime >= 1.99); assert.equal(audio.paused, false);
  assert.equal(f.snapshots.at(-1).state, "unavailable");
  owner.close(); f.resolveResume(); await f.advance(100);
  assert.equal(audio.paused, false); assert.equal(f.timers.size, 0);
  if (f.contexts.length) assert.equal(f.contexts[0].closed, 1);
});

test("cancel while resume is pending cannot create a late analysis graph", async () => {
  const f = fixture({ pending: true }), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); owner.close(); assert.equal(await owner.ready, false);
  f.resolveResume(); await f.advance(2000);
  assert.equal(f.contexts[0].sources.length, 0); assert.equal(f.contexts[0].closed, 1);
  assert.ok(audio.currentTime >= 1.99); assert.equal(audio.paused, false);
  assert.equal(f.snapshots.at(-1), null); assert.equal(f.timers.size, 0);
});

test("a captured track arriving after cancellation is stopped without touching original playback", async () => {
  const f = fixture({ lateTracks: true }), audio = f.element(), owner = f.hub.observe(audio);
  audio.emit("playing"); owner.close(); assert.equal(await owner.ready, false);
  const late = f.track(); audio.stream.addTrack(late); await f.advance(2000);
  assert.equal(late.stops, 1); assert.equal(f.contexts.length, 0);
  assert.equal(audio.paused, false); assert.ok(audio.currentTime >= 1.99); assert.equal(f.timers.size, 0);
});

test("media silence/unavailability wins while its owner exists; SAPI uses native otherwise", () => {
  const native = { state: "running", bands: [1], peak: 0.8 };
  const media = { state: "running", bands: new Array(24).fill(0), peak: 0 };
  assert.equal(measuredPlayback(native, media), media);
  const unavailable = { ...media, state: "unavailable" };
  assert.equal(measuredPlayback(native, unavailable), unavailable);
  assert.equal(measuredPlayback(native, null), native);
});
