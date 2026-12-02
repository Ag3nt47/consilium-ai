import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile, writeFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

const [, , port, file, resultFile] = process.argv;
assert.match(port ?? "", /^[0-9]+$/);
const fixture = await readFile(file);
assert.equal(fixture.toString("ascii", 0, 4), "RIFF");
assert.equal(fixture.toString("ascii", 8, 12), "WAVE");
let sampleBytes;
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
    sampleBytes = fixture.subarray(data, data + size);
  }
  offset = data + size + (size % 2);
}
assert.ok(pcmFormat && sampleBytes?.length > 32000 && sampleBytes.length % 2 === 0,
  "expected a 16 kHz mono speech fixture");

let target;
let discovery;
for (let tries = 0; tries < 70 && !target; tries++) {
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
    if (socket.readyState !== WebSocket.OPEN) {
      reject(new Error("The WebView2 debugger socket is closed."));
      return;
    }
    function cleanup() {
      clearTimeout(timer);
      socket.removeEventListener("message", receive);
      socket.removeEventListener("close", disconnect);
    }
    function disconnect({ code }) {
      cleanup();
      reject(new Error("The WebView2 debugger disconnected (" + code + ")."));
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
    socket.addEventListener("close", disconnect);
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

async function waitForAppBridge() {
  let context;
  for (let i = 0; i < 80; i++) {
    try {
      context = await evaluate(() => ({
        origin: location.origin,
        title: document.title,
        state: document.readyState,
        app: Boolean(document.querySelector(".sidebar")),
        bridge: typeof window.__TAURI_INTERNALS__?.invoke === "function",
      }), [], 2000);
      if (context.bridge && context.app) {
        console.log("Attached to the installed Consilium webview.");
        return;
      }
    } catch (error) {
      context = { error: error.message };
    }
    await sleep(250);
  }
  throw new Error("The installed Consilium UI and Tauri bridge did not become ready: " + JSON.stringify(context));
}

async function testInstalledWhisper() {
  const runtime = window.__TAURI_INTERNALS__;
  const model = await runtime.invoke("transcription_status");
  if (!model.installed) throw new Error("The installed app did not recognize the verified test model.");
  return runtime.invoke("transcribe_pcm", {
    requestId: "hosted-windows-speech", samples: Array.from(window.acceptancePcm), sampleRate: 16000,
  });
}

async function testInstalledAudio() {
  const pcm = window.acceptancePcm;
  const runtime = window.__TAURI_INTERNALS__;
  const event = "consilium://app-audio";
  const frames = [];
  const context = new AudioContext();
  let eventId;
  let lease;
  let sampler;
  try {
    await context.resume();
    const callback = runtime.transformCallback(({ payload }) => frames.push(payload));
    eventId = await runtime.invoke("plugin:event|listen", {
      event, handler: callback, target: { kind: "Any" },
    });
    lease = await runtime.invoke("start_app_audio_visualizer");
    const sound = context.createBuffer(1, pcm.length, 16000);
    sound.copyToChannel(pcm, 0);
    const player = context.createBufferSource();
    player.buffer = sound;
    const analyser = context.createAnalyser();
    analyser.fftSize = 1024;
    player.connect(analyser).connect(context.destination);
    const waveform = new Float32Array(analyser.fftSize);
    let graphPeak = 0;
    sampler = setInterval(() => {
      analyser.getFloatTimeDomainData(waveform);
      for (const sample of waveform) graphPeak = Math.max(graphPeak, Math.abs(sample));
    }, 30);
    await new Promise((resolve) => {
      player.onended = resolve;
      player.start();
    });
    await new Promise((resolve) => setTimeout(resolve, 900));
    const measured = frames.filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const stopped = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    const stoppedAgain = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    return {
      contextState: context.state,
      graphPeak,
      bandCount: lease.bandCount,
      source: lease.source,
      measuredFrames: measured.length,
      spokenFrames: measured.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      peak: measured.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
      lastPeak: measured.at(-1)?.peak ?? null,
      stopped,
      stoppedAgain,
    };
  } finally {
    clearInterval(sampler);
    await context.close().catch(() => {});
    if (lease) await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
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
  const contexts = [];
  media.getUserMedia = async function ({ audio, video }) {
    if (!audio || video) throw new Error("Voice chat requested an unexpected media device.");
    // Feed the renderer where the capture stream normally enters. The disposable runner
    // has no installed sound devices or physical microphone.
    const context = new AudioContext();
    contexts.push(context);
    const destination = context.createMediaStreamDestination();
    const player = context.createBufferSource();
    const buffer = context.createBuffer(1, window.acceptancePcm.length, 16000);
    buffer.copyToChannel(window.acceptancePcm, 0);
    player.buffer = buffer;
    player.connect(destination);
    await context.resume();
    player.start(context.currentTime + 1.5);
    const stream = destination.stream;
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
    let dictationStatus;
    for (let i = 0; i < 1650 && !posted; i++) {
      const canvas = drewSpeech ? null : document.querySelector(".voice-viz.user canvas");
      if (canvas) {
        const row = canvas.getContext("2d").getImageData(0, 10, canvas.width, 1).data;
        drewSpeech ||= row.some((value, index) => index % 4 === 3 && value > 0);
      }
      const status = document.querySelector(".voice-heard[role='status']")?.textContent;
      if (status?.startsWith("Local dictation:")) throw new Error(status.trim());
      dictationStatus = document.querySelector(".voice-heard")?.textContent?.trim();
      posted = [...document.querySelectorAll("article.msg.from-human")]
        .map((article) => article.textContent)
        .find((text) => /the council verified the transcription/i.test(text));
      if (!posted) await pause();
    }
    voiceToggle().click();
    for (let i = 0; i < 30 && streams.some((stream) => stream.active); i++) await pause();
    return {
      posted: Boolean(posted),
      drewSpeech,
      dictationStatus,
      captureCount: streams.length,
      captureClosed: streams.every((stream) => !stream.active),
    };
  } finally {
    if (voiceToggle()?.classList.contains("on")) voiceToggle().click();
    media.getUserMedia = original;
    for (const context of contexts) await context.close();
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
  await waitForAppBridge();
  const evidence = { completed: false, checks: {} };
  const failures = [];
  async function check(name, run) {
    try {
      evidence.checks[name] = { passed: true, result: await run() };
    } catch (error) {
      console.log(name + " did not pass:", error.message);
      evidence.checks[name] = { passed: false, error: error.message };
      failures.push(new Error(name + ": " + error.message));
    }
  }
  try {
    const chunkBytes = 2048;
    for (let offset = 0; offset < sampleBytes.length; offset += chunkBytes) {
      const chunk = sampleBytes.subarray(offset, offset + chunkBytes).toString("base64");
      await evaluate((encoded, start, total) => {
        window.acceptancePcm ??= new Float32Array(total);
        const decoded = Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0));
        const view = new DataView(decoded.buffer);
        for (let byte = 0; byte < decoded.byteLength; byte += 2) {
          window.acceptancePcm[(start + byte) / 2] = view.getInt16(byte, true) / 32768;
        }
        return true;
      }, [chunk, offset, sampleBytes.length / 2]);
    }
    await check("Installed Whisper fixture", async () => {
      const transcript = await evaluate(testInstalledWhisper, [], 180_000);
      assert.match(transcript.text.toLowerCase(), /the council verified the transcription/);
      console.log("Verified local Whisper transcription in installed Windows Consilium:", transcript.text);
      return transcript;
    });
    await check("Installed voice chat", async () => {
      const reduce = process.env.CHECK_REDUCED_MOTION === "true";
      if (reduce) {
        await command("Emulation.setEmulatedMedia", {
          features: [{ name: "prefers-reduced-motion", value: "reduce" }],
        }, 10_000);
        assert.equal(await evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches), true);
      }
      const microphone = await evaluate(testVoiceChat, [], 150_000);
      console.log("Microphone diagnostics:", JSON.stringify(microphone));
      assert.equal(microphone.captureCount, 1);
      assert.equal(microphone.captureClosed, true);
      assert.equal(microphone.posted, true);
      assert.equal(microphone.drewSpeech, true);
      console.log("Verified one shared microphone capture drove both the meter and a transcribed chat message, then closed.",
        reduce ? "(Reduced motion enabled.)" : "");
      return { ...microphone, reducedMotion: reduce };
    });
    await check("Installed local read-aloud", async () => {
      const previewTitle = await evaluate(openVoiceSettings);
      const readAloud = await evaluate(testLocalReadAloud, [previewTitle]);
      console.log("Local read-aloud diagnostics:", JSON.stringify(readAloud));
      assert.ok(readAloud.started && readAloud.finished && readAloud.local, JSON.stringify(readAloud));
      assert.ok(readAloud.activeFrames >= 2, JSON.stringify(readAloud));
      console.log("Verified the installed Settings preview selected a local voice and produced measured speech:", readAloud.voice);
      return readAloud;
    });
    await check("Web Audio and WASAPI playback", async () => {
      const result = await evaluate(testInstalledAudio);
      console.log("Playback diagnostics:", JSON.stringify(result));
      assert.equal(result.bandCount, 24);
      assert.equal(result.source, "app-process-tree");
      assert.equal(result.stopped, true);
      assert.equal(result.stoppedAgain, false);
      assert.ok(result.spokenFrames >= 2, JSON.stringify(result));
      assert.ok(result.lastPeak !== null && result.lastPeak < 0.002, JSON.stringify(result));
      console.log("Verified measured app speech followed by silence:", result.spokenFrames, "active frames");
      return result;
    });
    evidence.completed = true;
    if (failures.length) throw new AggregateError(failures, "Some installed audio checks failed");
  } finally {
    if (resultFile) await writeFile(resultFile, JSON.stringify(evidence, null, 2) + "\n");
  }
} finally {
  socket.close();
}
