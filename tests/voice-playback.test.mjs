import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import vm from "node:vm";
import * as picker from "../src/voice-pick.mjs";
import * as briefing from "../src/speech-briefing.mjs";
import { liveProgress } from "../src/live-progress.mjs";
import { createMediaPlaybackHub } from "../src/media-playback-spectrum.mjs";

const source = await readFile(new URL("../src/voice.ts", import.meta.url), "utf8");
const azureSource = await readFile(new URL("../src/azure-speech.ts", import.meta.url), "utf8");
const packSource = await readFile(new URL("../src/voice-packs.ts", import.meta.url), "utf8");
const require = createRequire(import.meta.url);
let compiled = null;
let compiledAzure = null;
let compiledPacks = null;
try {
  const packagePath = require.resolve("typescript/package.json");
  const compilerPackage = JSON.parse(await readFile(packagePath, "utf8"));
  const compiler = resolve(dirname(packagePath), compilerPackage.bin.tsc);
  const temporaryRoot = resolve(tmpdir());
  const prefix = "consilium-voice-playback-";
  const scratch = await mkdtemp(join(temporaryRoot, prefix));
  try {
    const entry = join(scratch, "voice.ts");
    const azureEntry = join(scratch, "azure-speech.ts");
    const packEntry = join(scratch, "voice-packs.ts");
    const output = join(scratch, "out");
    await writeFile(entry, source, "utf8");
    await writeFile(azureEntry, azureSource, "utf8");
    await writeFile(packEntry, packSource, "utf8");
    // Compile the unchanged module; runtime imports are supplied by the sandbox.
    execFileSync(process.execPath, [
      compiler,
      "--target", "ES2022",
      "--module", "CommonJS",
      "--noCheck",
      "--outDir", output,
      entry,
      azureEntry,
      packEntry,
    ], {
      cwd: scratch,
      encoding: "utf8",
      windowsHide: true,
      timeout: 60_000,
    });
    compiled = await readFile(join(output, "voice.js"), "utf8");
    compiledAzure = await readFile(join(output, "azure-speech.js"), "utf8");
    compiledPacks = await readFile(join(output, "voice-packs.js"), "utf8");
  } finally {
    if (dirname(scratch) !== temporaryRoot || !basename(scratch).startsWith(prefix)) {
      throw new Error("Unexpected temporary directory; refusing cleanup");
    }
    await rm(scratch, { recursive: true, force: true });
  }
} catch (error) {
  if (error?.code !== "MODULE_NOT_FOUND") throw error;
}

const playbackTest = compiled === null ? test.skip : test;

function playback({ voices, online = true, azure = false, choices = null, synthesize = () => new ArrayBuffer(8), meterReady = true, meterHub = null }) {
  const spoken = [];
  const requests = [];
  const audio = [];
  const revoked = [];
  const reports = [];
  const meters = [];
  const timers = new Map();
  let timerId = 0;
  const schedule = (callback) => {
    timers.set(++timerId, callback);
    return timerId;
  };
  const clear = (id) => timers.delete(id);
  const synth = {
    speaking: false,
    pending: false,
    paused: false,
    getVoices: () => voices,
    speak: (utterance) => spoken.push(utterance),
    cancel() {},
    pause() { this.paused = true; },
    resume() { this.paused = false; },
    addEventListener() {},
    removeEventListener() {},
  };
  class Utterance {
    constructor(text) {
      this.text = text;
      this.voice = null;
    }
  }
  const navigator = { onLine: online };
  const localStorage = {
    getItem: () => choices && JSON.stringify(choices),
    setItem() {},
    removeItem() {},
  };
  const window = {
    speechSynthesis: synth,
    SpeechSynthesisUtterance: Utterance,
    navigator,
    localStorage,
    setInterval: schedule,
    clearInterval: clear,
    setTimeout: schedule,
    clearTimeout: clear,
    addEventListener() {},
    removeEventListener() {},
  };
  const azureModule = { exports: {} };
  vm.runInNewContext(compiledAzure, {
    module: azureModule,
    exports: azureModule.exports,
    require(id) {
      if (id === "@tauri-apps/api/core") return { invoke: async (command, payload) => {
        if (command === "azure_speech_region") return azure ? "eastus" : null;
        assert.equal(command, "synthesize_azure_speech");
        requests.push(payload);
        return synthesize(payload);
      } };
      if (id === "./api") return { IN_APP: azure };
      if (id === "./platform") return { OS: "windows" };
      if (id === "./media-playback-spectrum.mjs") return { mediaPlayback: meterHub ?? { observe(element) {
        const meter = { element, closed: false, ready: Promise.resolve(meterReady), close() { this.closed = true; } };
        meters.push(meter); return meter;
      } } };
      throw new Error(`Unexpected Azure import: ${id}`);
    },
    Blob,
    URL: {
      createObjectURL: () => `blob:voice-${audio.length}`,
      revokeObjectURL: (url) => revoked.push(url),
    },
    Audio: class {
      constructor(url) {
        this.url = url;
        this.paused = true;
        this.plays = 0;
        this.listeners = new Map();
        this.readyState = 4;
        this.track = { readyState: "live", stops: 0, stop() { this.readyState = "ended"; this.stops++; } };
        this.stream = { getTracks: () => [this.track], getAudioTracks: () => [this.track], addEventListener() {}, removeEventListener() {} };
        audio.push(this);
      }
      async play() {
        this.plays++;
        this.paused = false;
        this.onplaying?.();
        for (const fn of this.listeners.get("playing") ?? []) fn();
      }
      addEventListener(name, fn) { if (!this.listeners.has(name)) this.listeners.set(name, new Set()); this.listeners.get(name).add(fn); }
      removeEventListener(name, fn) { this.listeners.get(name)?.delete(fn); }
      captureStream() { return this.stream; }
      pause() { this.paused = true; }
      removeAttribute() {}
      load() {}
    },
  }, { filename: "azure-speech.ts" });
  const module = { exports: {} };
  vm.runInNewContext(compiled, {
    module,
    exports: module.exports,
    require(id) {
      if (id === "./voice-pick.mjs") return picker;
      if (id === "./azure-speech") return azureModule.exports;
      const unexpectedRecording = () => {
        throw new Error("Playback must not start recording or transcription");
      };
      if (id === "./pcm-capture.worklet.js?worker&url") {
        return { default: "capture.js" };
      }
      if (id === "./microphone.mjs") {
        return { microphone: { acquire: unexpectedRecording } };
      }
      if (id === "./pcm-listener.mjs") {
        return { createPcmListener: unexpectedRecording };
      }
      if (id === "./transcription") {
        return {
          cancelTranscription: unexpectedRecording,
          getTranscriptionStatus: unexpectedRecording,
          transcribePcm: unexpectedRecording,
        };
      }
      throw new Error(`Unexpected runtime import: ${id}`);
    },
    window,
    navigator,
    localStorage,
    speechSynthesis: synth,
    SpeechSynthesisUtterance: Utterance,
    setInterval: schedule,
    clearInterval: clear,
    setTimeout: schedule,
    clearTimeout: clear,
    console,
  }, { filename: "voice.ts" });
  const api = module.exports;
  const speaker = new api.Speaker((state) => reports.push(state));
  return { api, speaker, spoken, reports, requests, audio, revoked, meters, window, azureReady: azureModule.exports.azureSpeechRegion() };
}

const remote = {
  name: "Microsoft Ryan Online (Natural) - English (United Kingdom)",
  lang: "en-GB",
  localService: false,
};
const local = { name: "Daniel", lang: "en-GB", localService: true };

const settleMedia = () => new Promise((resolve) => setImmediate(resolve));

// Use the real director, speaker and native playback. Only IPC and the audio device are simulated.
const peerVoice = "peer:test-host:piper/lessac";
const localVoice = "piper/lessac";
async function packPlayback({ decode = async () => ({ duration: 1 }) } = {}) {
  const { api, window, spoken, reports } = playback({ voices: [local] });
  const requests = [], cancelled = [], contexts = [], sources = [];
  const status = {
    personas: { gpt: { voice_id: peerVoice, stereo_pan: -0.5 } },
    packs: [{ ready: true, pack: { category: "local_fast", engine: "piper", voices: [{ id: localVoice }] } }],
    peer_voices: [{ id: peerVoice }], options: { phonetics: {} },
  };
  async function invoke(command, payload) {
    if (command === "voice_pack_status") return status;
    if (command === "voice_cancel") return cancelled.push(payload.requestId);
    assert.ok(["voice_synthesize", "voice_synthesize_stream"].includes(command));
    return new Promise((resolve, reject) => requests.push({ ...payload, command, resolve, reject }));
  }
  class Context {
    currentTime = 0;
    constructor() { contexts.push(this); }
    async resume() { this.state = "running"; }
    async suspend() { this.state = "suspended"; }
    async close() { this.state = "closed"; }
    createStereoPanner() { return { pan: {}, connect() {}, disconnect() {} }; }
    decodeAudioData(bytes) { return decode(bytes); }
    createBuffer(_, count, rate) { return { duration: count / rate, getChannelData: () => new Float32Array(count) }; }
    createBufferSource() {
      const source = {
        start() { this.started = true; }, stop() { this.stopped = true; },
        connect() {}, disconnect() { this.disconnected = true; },
      };
      sources.push(source);
      return source;
    }
  }
  const module = { exports: {} };
  vm.runInNewContext(compiledPacks, {
    module, exports: module.exports, window, crypto, atob, AudioContext: Context,
    require(id) {
      if (id === "./voice") return api;
      if (id === "./api") return { IN_APP: true };
      if (id === "./speech-briefing.mjs") return briefing;
      if (id === "./live-progress.mjs") return { liveProgress };
      if (id === "@tauri-apps/api/core") return { invoke, Channel: class {} };
      if (id === "@tauri-apps/api/event" || id === "./media-playback-spectrum.mjs") return {};
      throw new Error("Unexpected pack import " + id);
    },
  }, { filename: "voice-packs.ts" });
  await module.exports.refreshVoicePacks();
  const speaker = new module.exports.VoiceDirector((report) => reports.push(report));
  return { speaker, requests, cancelled, contexts, sources, reports, spoken };
}

playbackTest("a late paired WAV end cannot start queued speech while the human interrupts", async () => {
  const { speaker, requests, contexts, sources, reports } = await packPlayback();
  speaker.say("gpt", "GPT", "First.");
  await settleMedia();
  assert.equal(requests[0].voiceId, peerVoice);
  assert.equal(requests[0].command, "voice_synthesize");
  requests[0].resolve(new ArrayBuffer(8));
  await settleMedia();
  assert.ok(sources[0].started);
  const ended = sources[0].onended;
  speaker.pause();
  speaker.say("claude", "Claude", "Urgent.", 10);
  assert.equal(contexts[0].state, "suspended");
  ended();
  await settleMedia();
  assert.equal(requests.length, 1);
  assert.equal(speaker.isPaused, true);
  assert.equal(speaker.speakingText, "GPT: First.");
  speaker.resume();
  ended();
  await settleMedia();
  assert.equal(contexts[0].state, "closed");
  assert.equal(requests.length, 2);
  assert.equal(reports.at(-1).current.agent, "claude");
  speaker.stop();
});

playbackTest("stop during Web Audio startup sends neither a request nor a spurious cancellation", async () => {
  const { speaker, requests, cancelled, contexts } = await packPlayback();
  speaker.preview("gpt", "GPT");
  speaker.stop();
  await settleMedia();
  assert.equal(contexts[0].state, "closed");
  assert.deepEqual(requests, []);
  assert.deepEqual(cancelled, []);
});

playbackTest("interrupting a paired request cancels it and keeps the acknowledgement off PeerLink", async () => {
  const { speaker, requests, cancelled, contexts, sources, spoken } = await packPlayback();
  speaker.preview("gpt", "GPT");
  await settleMedia();
  speaker.stop();
  speaker.sayThinking("gpt", "GPT");
  requests[0].resolve(new ArrayBuffer(8));
  await settleMedia();
  assert.deepEqual(cancelled, [requests[0].requestId]);
  assert.equal(contexts[0].state, "closed");
  assert.equal(sources.length, 0);
  assert.equal(requests.length, 1);
  assert.equal(spoken.length, 1);
  speaker.stop();
});

playbackTest("skipping during paired audio decoding discards the late buffer without cancelling a finished transfer", async () => {
  let finishDecode;
  const { speaker, requests, cancelled, sources, reports } = await packPlayback({
    decode: () => new Promise((resolve) => { finishDecode = resolve; }),
  });
  speaker.preview("gpt", "GPT");
  await settleMedia();
  requests[0].resolve(new ArrayBuffer(8));
  await settleMedia();
  speaker.skip();
  finishDecode({ duration: 1 });
  await settleMedia();
  assert.equal(reports.at(-1).current, null);
  assert.equal(sources.length, 0);
  assert.deepEqual(cancelled, []);
});

playbackTest("a peer failure falls back locally once and stop releases every scheduled PCM source", async () => {
  const { speaker, requests, cancelled, sources, contexts, reports, spoken } = await packPlayback();
  speaker.say("gpt", "GPT", "Reply.");
  await settleMedia();
  requests[0].reject(new Error("Sharing disabled"));
  await settleMedia();
  assert.equal(requests[1].command, "voice_synthesize_stream");
  assert.equal(requests[1].voiceId, localVoice);
  const pcm = requests[1].onAudio.onmessage;
  const packet = { sample_rate: 24000, pcm_base64: "AAABAA==", done: false };
  pcm(packet);
  speaker.pause();
  pcm(packet);
  assert.equal(contexts[1].state, "suspended");
  speaker.resume();
  assert.equal(contexts[1].state, "running");
  speaker.stop();
  pcm(packet);
  pcm({ done: true });
  requests[1].resolve();
  await settleMedia();
  assert.deepEqual(cancelled, [requests[1].requestId]);
  assert.equal(sources.length, 2);
  assert.ok(sources.every((source) => source.stopped && source.disconnected && !source.onended));
  assert.ok(contexts.every((context) => context.state === "closed"));
  assert.equal(requests.length, 2);
  assert.equal(spoken.length, 0);
  assert.equal(reports.at(-1).current, null);
});

playbackTest("analysis failure never delays or recreates the original Blob playback", async () => {
  const { speaker, audio, requests, meters, revoked, spoken, azureReady } = playback({ voices: [local], azure: true, meterReady: false });
  await azureReady;
  speaker.say("gpt", "GPT", "The same audio must still play.");
  await settleMedia();
  assert.equal(requests.length, 1);
  assert.equal(audio.length, 1);
  assert.equal(audio[0].paused, false);
  assert.equal(meters.length, 1);
  audio[0].onended();
  assert.equal(meters[0].closed, true);
  assert.deepEqual(revoked, [audio[0].url]);
  assert.equal(spoken.length, 0);
});

playbackTest("captured-stream connection failure cannot interrupt the original element", async () => {
  let sourceStream, sourceCalls = 0, closed = 0, clock = 0;
  const meterHub = createMediaPlaybackHub({ createContext: () => ({
    state: "running", sampleRate: 44100, destination: {},
    get currentTime() { return clock += 0.03; },
    async resume() {},
    createAnalyser() { return { fftSize: 4096, frequencyBinCount: 2048, disconnect() {} }; },
    createGain() { return { gain: { value: 1 }, disconnect() {} }; },
    createMediaElementSource() { assert.fail("Original playback must not be rerouted"); },
    createMediaStreamSource(stream) {
      sourceCalls++; sourceStream = stream;
      return { connect() { throw new Error("analysis connection failed"); }, disconnect() {} };
    },
    async close() { closed++; },
  }) });
  const { speaker, audio, azureReady } = playback({ voices: [local], azure: true, meterHub });
  await azureReady; speaker.say("gpt", "GPT", "Keep the actual reply audible."); await settleMedia();
  assert.equal(sourceCalls, 1); assert.equal(sourceStream, audio[0].stream);
  assert.equal(audio.length, 1); assert.equal(audio[0].plays, 1); assert.equal(audio[0].paused, false);
  assert.equal(audio[0].track.stops, 1); assert.equal(closed, 1);
  audio[0].onended(); assert.equal(closed, 1);
});

playbackTest("cancel during analysis startup stops only the already-playing original element", async () => {
  let ready;
  const { speaker, audio, meters, revoked, azureReady } = playback({ voices: [local], azure: true, meterReady: new Promise(resolve => { ready = resolve; }) });
  await azureReady;
  speaker.say("gpt", "GPT", "Cancel before playback.");
  await settleMedia();
  assert.equal(audio.length, 1);
  assert.equal(audio[0].paused, false);
  speaker.stop();
  ready(false);
  await settleMedia();
  assert.equal(audio.length, 1);
  assert.equal(audio[0].paused, true);
  assert.equal(audio[0].plays, 1);
  assert.equal(meters[0].closed, true);
  assert.deepEqual(revoked, [audio[0].url]);
});

playbackTest("pause and resume never wait for analysis readiness", async () => {
  for (const resumeEarly of [false, true]) {
    let ready;
    const { speaker, audio, azureReady } = playback({ voices: [local], azure: true, meterReady: new Promise(resolve => { ready = resolve; }) });
    await azureReady; speaker.say("gpt", "GPT", "Wait for the playback graph."); await settleMedia();
    speaker.pause(); if (resumeEarly) speaker.resume();
    assert.equal(audio[0].plays, resumeEarly ? 2 : 1);
    ready(true); await settleMedia();
    assert.equal(audio[0].plays, resumeEarly ? 2 : 1);
    if (!resumeEarly) { speaker.resume(); assert.equal(audio[0].plays, 2); }
    speaker.stop();
  }
});

playbackTest("late analysis failure cannot finish or replace the current spoken reply", async () => {
  let ready;
  const { speaker, audio, requests, azureReady } = playback({ voices: [local], azure: true, meterReady: new Promise(resolve => { ready = resolve; }) });
  await azureReady; speaker.say("gpt", "GPT", "Keep this reply playing."); await settleMedia();
  ready(false); await settleMedia();
  assert.equal(audio.length, 1); assert.equal(audio[0].paused, false); assert.equal(audio[0].plays, 1);
  assert.equal(speaker.speakingText, "GPT: Keep this reply playing.");
  assert.equal(requests.length, 1);
  audio[0].onended();
});

playbackTest("configured Azure uses per-agent voices and shares the reply and preview queue", async () => {
  const { speaker, spoken, reports, requests, audio, revoked, azureReady } = playback({ voices: [local], azure: true });
  assert.equal(await azureReady, "eastus");
  speaker.say("claude-msi", "Claude", "It's ready.");
  speaker.preview("gemini", "Gemini");
  await settleMedia();
  assert.equal(requests[0].voice, "ryan");
  assert.equal(speaker.speakingText, "Claude: It's ready.");
  assert.equal(audio.length, 1);
  speaker.pause();
  assert.equal(audio[0].paused, true);
  speaker.resume();
  assert.equal(audio[0].paused, false);
  audio[0].onended();
  await settleMedia();
  assert.equal(requests[1].voice, "andrew");
  assert.equal(requests[1].text, "Hello, this is Gemini.");
  audio[1].onended();
  assert.deepEqual(revoked, ["blob:voice-0", "blob:voice-1"]);
  assert.equal(reports.at(-1).current, null);
  assert.equal(spoken.length, 0);
});

playbackTest("offline and explicit installed choices never send a reply to Azure", async () => {
  for (const options of [{ online: false }, { choices: { claude: local.name } }]) {
    const { speaker, spoken, requests, azureReady } = playback({ voices: [local], azure: true, ...options });
    await azureReady;
    speaker.say("claude", "Claude", "Use the system voice.");
    assert.equal(spoken[0].voice, local);
    assert.equal(requests.length, 0);
  }
});

playbackTest("Azure has distinct built-in voices and stable custom presets", async () => {
  const { speaker, requests, audio, azureReady } = playback({ voices: [local], azure: true });
  await azureReady;
  for (const agent of ["gpt", "claude", "gemini", "grok", "deepseek", "planner", "proofreader", "planner"]) {
    speaker.say(agent, agent, "A reply.");
    await settleMedia();
    audio.at(-1).onended();
  }
  const presets = requests.map(({ voice }) => voice);
  assert.deepEqual(presets.slice(0, 5), ["ava", "ryan", "andrew", "brian", "jenny"]);
  assert.equal(new Set(presets.slice(0, 7)).size, 7);
  assert.equal(presets[5], presets[7]);
});

playbackTest("an Azure failure before playback retries the same reply on-device", async () => {
  let fail;
  const { speaker, spoken, requests, azureReady } = playback({
    voices: [remote, local], azure: true,
    synthesize: () => new Promise((_resolve, reject) => { fail = reject; }),
  });
  await azureReady;
  speaker.say("claude", "Claude", "First reply.");
  speaker.say("claude", "Claude", "Second reply.");
  speaker.pause();
  fail(new Error("network offline"));
  await settleMedia();
  assert.equal(spoken.length, 0);
  speaker.resume();
  assert.equal(spoken[0].text, "Claude: First reply.");
  assert.equal(spoken[0].voice, local);
  spoken[0].onend();
  assert.equal(spoken[1].text, "Claude: Second reply.");
  assert.equal(spoken[1].voice, local);
  assert.equal(requests.length, 1);
});

playbackTest("skipping an Azure request discards its late result", async () => {
  let deliver;
  const { speaker, reports, audio, azureReady } = playback({
    voices: [local], azure: true,
    synthesize: () => new Promise((resolve) => { deliver = resolve; }),
  });
  await azureReady;
  speaker.say("claude", "Claude", "Skip me.");
  speaker.skip();
  deliver(new ArrayBuffer(8));
  await settleMedia();
  assert.equal(audio.length, 0);
  assert.equal(reports.at(-1).current, null);
});

playbackTest("failed online playback retries locally and ignores stale callbacks", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "First reply.");
  speaker.say("claude", "Claude", "Second reply.");
  assert.equal(spoken.length, 1);
  assert.equal(spoken[0].voice, remote);

  const failed = spoken[0];
  failed.onerror({ error: "network" });
  assert.equal(spoken.length, 2);
  assert.equal(spoken[1].voice, local);

  failed.onend();
  failed.onerror({ error: "network" });
  assert.equal(spoken.length, 2, "stale events must not advance the queue");

  spoken[1].onend();
  assert.equal(spoken.length, 3);
  assert.equal(spoken[2].voice, local, "cooldown must also cover queued replies");
  spoken[2].onend();
  assert.equal(reports.at(-1).current, null);
  assert.equal(reports.at(-1).queued.length, 0);
  speaker.stop();
});

playbackTest("failure of the local retry finishes without another attempt", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "A reply.");
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 2);
  spoken[1].onerror({ error: "synthesis-failed" });
  assert.equal(spoken.length, 2);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("an unavailable local fallback never repeats the failed online voice", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote] });
  speaker.say("claude", "Claude", "A reply.");
  assert.equal(spoken.length, 1);
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 1);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("offline playback, previews and acknowledgements avoid unspecified voices", () => {
  const { speaker, spoken } = playback({ voices: [remote], online: false });
  speaker.preview("claude", "Claude");
  speaker.sayThinking("claude", "Claude");
  speaker.say("claude", "Claude", "A reply.");
  assert.equal(spoken.length, 0);
  speaker.stop();
});

playbackTest("failure after playback starts does not repeat the reply", () => {
  const { speaker, spoken, reports } = playback({ voices: [remote, local] });
  speaker.say("claude", "Claude", "A reply.");
  spoken[0].onstart();
  spoken[0].onerror({ error: "network" });
  assert.equal(spoken.length, 1);
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("a queued answer starts once after its Thinking acknowledgement", () => {
  const { speaker, spoken, reports } = playback({ voices: [local] });
  speaker.sayThinking("claude", "Claude");
  assert.equal(spoken.length, 1);
  assert.equal(spoken[0].rate, 1.15);

  const acknowledgement = spoken[0];
  speaker.say("claude", "Claude", "The actual answer.");
  assert.equal(spoken.length, 1, "the answer waits for the acknowledgement");
  assert.equal(reports.at(-1).queued.length, 1);

  acknowledgement.onend();
  assert.equal(spoken.length, 2, "the answer starts when the acknowledgement finishes");
  assert.equal(spoken[1].text, "Claude: The actual answer.");

  acknowledgement.onend();
  assert.equal(spoken.length, 2, "a stale acknowledgement callback cannot start it twice");
  spoken[1].onend();
  assert.equal(reports.at(-1).current, null);
  speaker.stop();
});

playbackTest("urgent announcements pre-empt normal playback and retain waiting replies", () => {
  const { speaker, spoken, reports } = playback({ voices: [local] });
  speaker.say("claude", "Claude", "Routine update.");
  speaker.say("gpt", "GPT", "Waiting update.");
  speaker.say("gemini", "Gemini", "Your approval is needed.", 10);
  assert.equal(spoken.length, 2);
  assert.equal(spoken[1].text, "Gemini: Your approval is needed.");
  spoken[0].onend();
  assert.equal(spoken.length, 2, "the interrupted utterance cannot advance another reply");
  spoken[1].onend();
  assert.equal(spoken[2].text, "GPT: Waiting update.");
  spoken[2].onend();
  assert.equal(reports.at(-1).current, null);
});

playbackTest("a paused system voice defers a failed reply once and discards it on skip or stop", () => {
  for (const action of ["resume", "skip", "stop"]) {
    const { speaker, spoken, window } = playback({ voices: [remote, local], choices: { gpt: remote.name } });
    speaker.say("gpt", "GPT", "First.");
    speaker.say("claude", "Claude", "Second.");
    speaker.pause();
    spoken[0].onerror({ error: "network" });
    spoken[0].onend();
    assert.equal(spoken.length, 1);
    speaker[action]();
    assert.equal(window.speechSynthesis.paused, false);
    if (action === "resume") {
      assert.equal(spoken[1].text, "GPT: First.");
      assert.equal(spoken[1].voice, local);
      spoken[1].onend();
    }
    if (action === "stop") {
      speaker.resume();
      assert.equal(spoken.length, 1);
    } else {
      assert.equal(spoken.at(-1).text, "Claude: Second.");
    }
    speaker.stop();
  }
});

playbackTest("an urgent reply waits while the human has paused the speaking floor", () => {
  const { speaker, spoken } = playback({ voices: [local] });
  speaker.say("claude", "Claude", "A reply.");
  speaker.pause();
  speaker.say("gemini", "Gemini", "Urgent request.", 10);
  assert.equal(spoken.length, 1);
  speaker.resume();
  spoken[0].onend();
  assert.equal(spoken[1].text, "Gemini: Urgent request.");
  speaker.stop();
});

if (compiled === null) {
  test("voice playback tests run after frontend dependencies are installed", {
    skip: "TypeScript is unavailable before npm ci",
  }, () => {});
}

playbackTest("spoken interruptions keep words outside the Latin alphabet", () => {
  const { api } = playback({ voices: [local] });
  for (const heard of ["Подождите, пожалуйста!", "انتظر لحظة", "ज़रा रुकिए"]) {
    assert.equal(api.isEcho(heard, "The next step is ready."), false, heard);
    assert.equal(api.startsInterrupt(heard, "The next step is ready."), true, heard);
    assert.equal(api.startsInterrupt(heard, heard.toUpperCase()), false, "speaker echo");
  }
  assert.equal(api.startsInterrupt("Пауза!", "The next step is ready."), false, "one word");
  assert.equal(api.startsInterrupt("... ' '", "Reading"), false, "punctuation");
});

playbackTest("echo detection respects word boundaries, equivalent spellings and the overlap threshold", () => {
  const { api } = playback({ voices: [local] });
  assert.equal(api.startsInterrupt("garçon", "Reading"), false, "an accent cannot split one word");
  assert.equal(api.isEcho("café déjà prêt".normalize("NFD"), "CAFÉ DÉJÀ PRÊT"), true);
  assert.equal(api.isEcho("don't pause", "Don’t pause."), true);
  const spoken = "Один два три";
  assert.equal(api.isEcho("один два три четыре пять", spoken), true);
  assert.equal(api.startsInterrupt("один два четыре пять", spoken), true);
});
