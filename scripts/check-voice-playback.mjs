// Run with an existing Playwright installation (CONSILIUM_PLAYWRIGHT_MODULE) and browser.
// Exercises Web Audio with synthetic IPC responses. No microphone, speakers, packs or peers.
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { build } from "vite";

const { CONSILIUM_PLAYWRIGHT_MODULE: modulePath, CONSILIUM_VOICE_BROWSER: engine = "chromium",
  CONSILIUM_VOICE_EXECUTABLE: executablePath } = process.env;
assert.ok(["chromium", "webkit"].includes(engine), "Select chromium or webkit");
const playwright = await import(modulePath ? pathToFileURL(modulePath).href : "playwright");
const bundle = await build({
  configFile: false, logLevel: "error",
  build: { write: false, lib: { entry: "src/voice-packs.ts", formats: ["iife"], name: "voices" } },
});
const script = [bundle].flat().flatMap((part) => part.output).find((file) => file.isEntry);
assert.ok(script, "Missing playback entry point");
const browser = await playwright[engine].launch({ headless: true, executablePath });
try {
  const page = await browser.newPage();
  // Supply a secure loopback origin for crypto.randomUUID without starting a server.
  const origin = "http://127.0.0.1/";
  await page.route("**/*", (route) => route.request().url() === origin
    ? route.fulfill({ contentType: "text/html", body: "<button>Play</button>" }) : route.abort());
  await page.goto(origin);
  await page.evaluate(() => {
    // Keep fallback audio silent even if Web Audio fails.
    Object.defineProperty(window, "speechSynthesis", { value: null });
    window.Audio = class { constructor() { throw new Error("Unexpected media element"); } };
    const contexts = window.contexts = [];
    window.AudioContext = class extends AudioContext {
      constructor() {
        super();
        this.monitor = this.createAnalyser();
        const mute = this.createGain();
        mute.gain.value = 0;
        this.monitor.connect(mute).connect(super.destination);
        contexts.push(this);
      }
      get destination() { return this.monitor; }
    };
    // Four seconds of mono 16-bit audio. The meter is upstream of the silent output.
    const rate = 16000;
    const wav = new ArrayBuffer(44 + 4 * rate * 2);
    const view = new DataView(wav);
    const tag = (at, value) => new Uint8Array(wav, at, 4).set(new TextEncoder().encode(value));
    const u32 = (at, value) => view.setUint32(at, value, true);
    const u16 = (at, value) => view.setUint16(at, value, true);
    tag(0, "RIFF"); u32(4, wav.byteLength - 8); tag(8, "WAVE"); tag(12, "fmt ");
    u32(16, 16); u16(20, 1); u16(22, 1); u32(24, rate); u32(28, rate * 2);
    u16(32, 2); u16(34, 16); tag(36, "data"); u32(40, wav.byteLength - 44);
    for (let i = 0; i < rate * 4; i++) u16(44 + i * 2, 5000 * Math.sin(2 * Math.PI * i * 440 / rate));
    const chunk = btoa(String.fromCharCode(...new Uint8Array(wav, 44, 8000)));
    const peer = "peer:test-host:piper/lessac";
    const local = "piper/lessac";
    window.calls = [];
    window.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      async invoke(command, args) {
        if (command === "voice_pack_status") return {
          personas: { paired: { voice_id: peer, stereo_pan: 0 } }, peer_voices: [{ id: peer }],
          packs: [{ ready: true, pack: { engine: "piper", category: "local_fast", voices: [{ id: local }] } }],
        };
        window.calls.push(command);
        if (command === "voice_synthesize" && args.voiceId === peer) return wav.slice(0);
        if (command === "voice_synthesize_stream" && args.voiceId === local) {
          for (let i = 0; i < 16; i++) args.onAudio.onmessage({ sample_rate: rate, pcm_base64: chunk, done: false });
          args.onAudio.onmessage({ done: true });
          return;
        }
        throw new Error("Unexpected command " + command);
      },
    };
  });
  await page.addScriptTag({ content: script.code });
  await page.evaluate(async () => {
    await window.voices.refreshVoicePacks();
    const speaker = window.speaker = new window.voices.VoiceDirector((report) => { window.report = report; });
    document.querySelector("button").onclick = () => {
      window.began = performance.now();
      speaker.preview(window.agent, "Test");
    };
  });
  // Chromium exposes renderer metrics. These exclude the Rust process and real TTS engines.
  const cdp = engine === "chromium" ? await page.context().newCDPSession(page) : null;
  await cdp?.send("Performance.enable");
  async function metrics() {
    if (!cdp) return null;
    const { metrics } = await cdp.send("Performance.getMetrics");
    return Object.fromEntries(metrics.map(({ name, value }) => [name, value]));
  }
  const before = await metrics();
  const runs = [];
  for (const agent of ["paired", "local", "paired", "local"]) {
    await page.evaluate((value) => { window.agent = value; }, agent);
    await page.click("button");
    runs.push(await page.evaluate(async () => {
      const { speaker, contexts, agent, began } = window;
      const context = contexts.at(-1);
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
      async function until(check, phase) {
        const start = performance.now();
        while (!check()) {
          if (performance.now() - start > 3000) throw new Error(agent + " timed out at " + phase);
          await wait(5);
        }
        return performance.now();
      }
      const samples = new Float32Array(2048);
      const signal = await until(() => {
        context.monitor.getFloatTimeDomainData(samples);
        return samples.some((value) => Math.abs(value) > 0.01);
      }, "signal");
      const pause = performance.now();
      speaker.pause();
      const suspended = await until(() => context.state === "suspended", "pause");
      const held = context.currentTime;
      await wait(100);
      if (!speaker.isPaused || context.currentTime !== held) throw new Error("Playback advanced during pause");
      const resume = performance.now();
      speaker.resume();
      const running = await until(() => context.currentTime > held, "resume");
      const stop = performance.now();
      speaker.stop();
      const closed = await until(() => context.state === "closed", "stop");
      if (window.report.current || window.report.queued.length || speaker.speakingText) throw new Error("Speech survived stop");
      return { agent, signalMs: signal - began, pauseMs: suspended - pause, resumeMs: running - resume, stopMs: closed - stop };
    }));
  }
  const after = await metrics();
  const renderer = after && {
    taskTimeMs: (after.TaskDuration - before.TaskDuration) * 1000,
    jsHeapBytesBefore: before.JSHeapUsedSize, jsHeapBytesAfter: after.JSHeapUsedSize,
  };
  const result = await page.evaluate(() => ({
    calls: window.calls, closed: window.contexts.filter((c) => c.state === "closed").length,
  }));
  assert.deepEqual(result.calls, runs.map(({ agent }) => agent === "paired" ? "voice_synthesize" : "voice_synthesize_stream"));
  assert.equal(result.closed, runs.length);
  console.log(JSON.stringify({ platform: process.platform, engine, version: browser.version(), renderer, ...result, runs },
    (_, value) => typeof value === "number" ? Math.round(value * 10) / 10 : value, 2));
} finally {
  await browser.close();
}
