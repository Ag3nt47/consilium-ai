import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

const [, , port, file] = process.argv;
assert.match(port ?? "", /^[0-9]+$/);
const fixture = await readFile(file);
assert.equal(fixture.toString("ascii", 0, 4), "RIFF");
assert.equal(fixture.toString("ascii", 8, 12), "WAVE");
let samples;
let pcmFormat = false;
for (let offset = 12; offset + 8 <= fixture.length;) {
  const name = fixture.toString("ascii", offset, offset + 4);
  const size = fixture.readUInt32LE(offset + 4);
  const data = offset + 8;
  assert.ok(data + size <= fixture.length, "invalid WAV chunk");
  if (name === "fmt " && size >= 16) {
    pcmFormat = fixture.readUInt16LE(data) === 1 && fixture.readUInt16LE(data + 2) === 1
      && fixture.readUInt32LE(data + 4) === 16000 && fixture.readUInt16LE(data + 14) === 16;
  }
  if (name === "data") {
    samples = Array.from({ length: Math.floor(size / 2) }, (_, index) => fixture.readInt16LE(data + index * 2) / 32768);
  }
  offset = data + size + (size % 2);
}
assert.ok(pcmFormat && samples?.length > 16000, "expected a 16 kHz mono speech fixture");

let target;
let discovery;
for (let tries = 0; tries < 120 && !target; tries++) {
  try {
    const response = await fetch("http://127.0.0.1:" + port + "/json/list", {
      signal: AbortSignal.timeout(1000),
    });
    const pages = response.ok ? await response.json() : [];
    discovery = { status: response.status, targets: pages.map(({ type, url, title }) => ({ type, url, title })) };
    target = pages.find(({ type, url }) => type === "page" && /^https?:\/\/tauri\.localhost(?:\/|$)/.test(url));
  } catch (error) {
    discovery = error.cause?.code ?? error.message;
  }
  if (!target) await sleep(250);
}
assert.ok(target, "the isolated installed Consilium webview did not appear: " + JSON.stringify(discovery));
const address = new URL(target.webSocketDebuggerUrl);
assert.ok(address.protocol === "ws:" && ["127.0.0.1", "localhost"].includes(address.hostname) && address.port === port);
const socket = new WebSocket(address);
await once(socket, "open", { signal: AbortSignal.timeout(10_000) });

let nextRequest = 0;
function command(method, params, timeout) {
  const id = ++nextRequest;
  return new Promise((resolve, reject) => {
    function cleanup() {
      clearTimeout(timer);
      socket.removeEventListener("message", receive);
    }
    function receive({ data }) {
      const reply = JSON.parse(data);
      if (reply.id !== id) return;
      cleanup();
      const exception = reply.result?.exceptionDetails;
      if (reply.error || exception) {
        reject(new Error(reply.error?.message ?? exception.exception?.description ?? exception.text));
      } else {
        resolve(reply.result);
      }
    }
    const timer = setTimeout(() => {
      cleanup();
      reject(new Error(method + " timed out"));
    }, timeout);
    socket.addEventListener("message", receive);
    socket.send(JSON.stringify({ id, method, params }));
  });
}

async function evaluate(procedure, args = [], timeout = 30_000) {
  const expression = "(" + procedure.toString() + ")(..." + JSON.stringify(args) + ")";
  const reply = await command("Runtime.evaluate", {
    expression, awaitPromise: true, returnByValue: true, userGesture: true,
  }, timeout);
  return reply.result.value;
}

async function waitForTauriRuntime() {
  let state;
  for (let attempt = 0; attempt < 80; attempt++) {
    state = await evaluate(() => ({
      url: location.href,
      title: document.title,
      readyState: document.readyState,
      isTauri: globalThis.isTauri === true,
      hasInternals: typeof globalThis.__TAURI_INTERNALS__ === "object",
      hasInvoke: typeof globalThis.__TAURI_INTERNALS__?.invoke === "function",
    }));
    if (state.hasInvoke) return state;
    await sleep(250);
  }
  throw new Error("Tauri IPC did not initialize in the installed WebView: " + JSON.stringify(state));
}

async function testInstalledAudio(pcm) {
  const runtime = window.__TAURI_INTERNALS__;
  const event = "consilium://app-audio";
  const frames = [];
  const context = new AudioContext();
  let eventId;
  let lease;
  let replacement;
  try {
    await context.resume();
    await runtime.invoke("transcription_install_model");

    const cancelRequest = "hosted-windows-cancel";
    const cancelPcm = Array.from({ length: 16_000 * 45 }, (_, index) => pcm[index % pcm.length]);
    const pending = runtime.invoke("transcribe_pcm", {
      requestId: cancelRequest, samples: cancelPcm, sampleRate: 16000,
    });
    let cancelled = false;
    for (let attempt = 0; attempt < 50 && !cancelled; attempt++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      cancelled = await runtime.invoke("cancel_transcription", { requestId: cancelRequest });
    }
    let cancelRejected = false;
    try {
      await pending;
    } catch {
      cancelRejected = true;
    }
    if (!cancelled || !cancelRejected) throw new Error("The installed transcription request did not cancel cleanly");

    const completed = await runtime.invoke("transcribe_pcm", {
      requestId: "hosted-windows-retry", samples: pcm, sampleRate: 16000,
    });
    const callback = runtime.transformCallback(({ payload }) => frames.push(payload));
    eventId = await runtime.invoke("plugin:event|listen", {
      event, handler: callback, target: { kind: "Any" },
    });
    lease = await runtime.invoke("start_app_audio_visualizer");
    const sound = context.createBuffer(1, pcm.length, 16000);
    sound.copyToChannel(new Float32Array(pcm), 0);
    const player = context.createBufferSource();
    player.buffer = sound;
    player.connect(context.destination);
    await new Promise((resolve) => {
      player.onended = resolve;
      player.start();
    });
    await new Promise((resolve) => setTimeout(resolve, 900));
    const measured = frames.filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const stopped = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    await new Promise((resolve) => setTimeout(resolve, 100));
    const terminal = frames.find(({ leaseId, state }) => leaseId === lease.leaseId && state === "stopped");
    const stoppedAgain = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    replacement = await runtime.invoke("start_app_audio_visualizer");
    const staleStop = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    const replacementStop = await runtime.invoke("stop_app_audio_visualizer", { leaseId: replacement.leaseId });
    return {
      text: completed.text,
      bandCount: lease.bandCount,
      source: lease.source,
      measuredFrames: measured.length,
      spokenFrames: measured.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      lastPeak: measured.at(-1)?.peak ?? null,
      cancelled,
      cancelRejected,
      stopped,
      stoppedAgain,
      terminalBands: terminal?.bands ?? null,
      terminalPeak: terminal?.peak ?? null,
      staleStop,
      replacementStop,
    };
  } finally {
    await context.close().catch(() => {});
    if (lease) await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    if (replacement) await runtime.invoke("stop_app_audio_visualizer", { leaseId: replacement.leaseId });
    if (eventId !== undefined) {
      window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(event, eventId);
      await runtime.invoke("plugin:event|unlisten", { event, eventId });
    }
  }
}

async function testVoiceChat() {
  const media = navigator.mediaDevices;
  const original = media.getUserMedia;
  const streams = [];
  media.getUserMedia = async function (constraints) {
    const stream = await original.call(this, constraints);
    streams.push(stream);
    return stream;
  };
  const pause = () => new Promise((resolve) => setTimeout(resolve, 80));
  const voiceToggle = () => document.querySelector("button.voice-toggle");
  try {
    const newChat = [...document.querySelectorAll("button")]
      .find((button) => button.textContent.trim() === "+ New conversation");
    if (!newChat) throw new Error("New conversation control is missing");
    newChat.click();
    for (let i = 0; i < 40 && (!voiceToggle() || voiceToggle().disabled); i++) await pause();
    if (!voiceToggle() || voiceToggle().disabled) throw new Error("Voice chat cannot be enabled");
    voiceToggle().click();
    let drewSpeech = false;
    let posted;
    for (let i = 0; i < 220 && !posted; i++) {
      const canvas = document.querySelector(".voice-viz.user canvas");
      if (canvas) {
        const row = canvas.getContext("2d").getImageData(0, 10, canvas.width, 1).data;
        drewSpeech ||= row.some((value, index) => index % 4 === 3 && value > 0);
      }
      const status = document.querySelector(".voice-heard[role='status']")?.textContent;
      if (status?.startsWith("Local dictation:")) throw new Error(status.trim());
      posted = [...document.querySelectorAll("article.msg.from-human")]
        .map((article) => article.textContent)
        .find((text) => /the council verified the transcription/i.test(text));
      if (!posted) await pause();
    }
    if (!posted) throw new Error("The microphone fixture was not sent as a human chat message");
    voiceToggle().click();
    for (let i = 0; i < 30 && streams.some((stream) => stream.active); i++) await pause();
    return { drewSpeech, captureCount: streams.length, captureClosed: streams.every((stream) => !stream.active) };
  } finally {
    if (voiceToggle()?.classList.contains("on")) voiceToggle().click();
    media.getUserMedia = original;
  }
}

async function openVoiceSettings() {
  const settings = [...document.querySelectorAll(".sidebar-actions button")]
    .find((button) => button.textContent.trim() === "Settings");
  if (!settings) throw new Error("The Settings button is missing");
  settings.click();
  for (let i = 0; i < 100; i++) {
    const preview = document.querySelector(".modal button[title^='Hear a sample of ']");
    if (preview && speechSynthesis.getVoices().some((voice) => voice.localService)) return preview.title;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("The installed app did not show a local voice preview");
}

async function testLocalReadAloud(previewTitle) {
  const runtime = window.__TAURI_INTERNALS__;
  const event = "consilium://app-audio";
  const frames = [];
  const speech = window.speechSynthesis;
  const speak = speech.speak;
  let utterance;
  let started = false;
  let finished = false;
  let error;
  let eventId;
  let lease;
  speech.speak = function (next) {
    utterance = next;
    next.addEventListener("start", () => { started = true; }, { once: true });
    next.addEventListener("end", () => { finished = true; }, { once: true });
    next.addEventListener("error", (event) => { error = event.error; }, { once: true });
    return speak.call(this, next);
  };
  try {
    const preview = [...document.querySelectorAll(".modal button")].find((button) => button.title === previewTitle);
    if (!preview) throw new Error("The installed local-preview button disappeared");
    const callback = runtime.transformCallback(({ payload }) => frames.push(payload));
    eventId = await runtime.invoke("plugin:event|listen", {
      event, handler: callback, target: { kind: "Any" },
    });
    lease = await runtime.invoke("start_app_audio_visualizer");
    preview.click();
    for (let i = 0; i < 80 && !finished && !error; i++) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (error) throw new Error("System read-aloud failed: " + error);
    return {
      started,
      finished,
      voice: utterance?.voice?.name ?? null,
      local: utterance?.voice?.localService ?? false,
      activeFrames: frames.filter(({ leaseId, state, peak }) =>
        leaseId === lease.leaseId && state === "running" && peak > 0.002).length,
    };
  } finally {
    speech.speak = speak;
    speech.cancel();
    document.querySelector(".modal button[title='Close Settings']")?.click();
    if (lease) await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    if (eventId !== undefined) {
      window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(event, eventId);
      await runtime.invoke("plugin:event|unlisten", { event, eventId });
    }
  }
}

try {
  const runtimeState = await waitForTauriRuntime();
  console.log("Connected to installed Tauri WebView:", JSON.stringify(runtimeState));
  const result = await evaluate(testInstalledAudio, [samples], 180_000);
  assert.match(result.text.toLowerCase(), /the council verified the transcription/);
  assert.equal(result.bandCount, 24);
  assert.equal(result.source, "app-process-tree");
  assert.equal(result.cancelled, true);
  assert.equal(result.cancelRejected, true);
  assert.ok(result.spokenFrames >= 2, JSON.stringify(result));
  assert.ok(result.lastPeak !== null && result.lastPeak < 0.002, JSON.stringify(result));
  assert.equal(result.stopped, true);
  assert.equal(result.stoppedAgain, false);
  assert.deepEqual(result.terminalBands, Array(24).fill(0));
  assert.equal(result.terminalPeak, 0);
  assert.equal(result.staleStop, false);
  assert.equal(result.replacementStop, true);
  console.log("Verified local Whisper transcription in installed Windows Consilium:", result.text);
  console.log("Verified measured app speech followed by silence:", result.spokenFrames, "active frames");

  const reduce = process.env.CHECK_REDUCED_MOTION === "true";
  if (reduce) {
    await command("Emulation.setEmulatedMedia", {
      features: [{ name: "prefers-reduced-motion", value: "reduce" }],
    }, 10_000);
    assert.equal(await evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches), true);
  }
  const microphone = await evaluate(testVoiceChat);
  assert.equal(microphone.captureCount, 1);
  assert.equal(microphone.captureClosed, true);
  assert.equal(microphone.drewSpeech, true);
  console.log("Verified one shared microphone capture drove both the meter and a transcribed chat message, then closed.",
    reduce ? "(Reduced motion enabled.)" : "");

  const previewTitle = await evaluate(openVoiceSettings);
  const readAloud = await evaluate(testLocalReadAloud, [previewTitle]);
  assert.ok(readAloud.started && readAloud.finished && readAloud.local, JSON.stringify(readAloud));
  assert.ok(readAloud.activeFrames >= 2, JSON.stringify(readAloud));
  console.log("Verified the installed Settings preview selected a local voice and produced measured speech:", readAloud.voice);
} finally {
  socket.close();
}
