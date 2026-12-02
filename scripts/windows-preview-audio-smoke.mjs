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
    const callback = runtime.transformCallback(({ payload }) => frames.push({
      ...payload, receivedAt: performance.now(),
    }));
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
    let endedAt;
    let postEndStart;
    let playbackStartedAtUnixMs;
    let playbackEndedAtUnixMs;
    await new Promise((resolve) => {
      player.onended = () => {
        playbackEndedAtUnixMs = Date.now();
        endedAt = performance.now();
        postEndStart = frames.length;
        resolve();
      };
      playbackStartedAtUnixMs = Date.now();
      player.start();
    });
    await new Promise((resolve) => setTimeout(resolve, 900));
    const during = frames.slice(0, postEndStart)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const after = frames.slice(postEndStart)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const postEndFirstAt = after.at(0)?.receivedAt;
    const postEndLastAt = after.at(-1)?.receivedAt;
    const stopped = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    const stoppedAgain = await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    return {
      contextState: context.state,
      playbackStartedAtUnixMs,
      playbackEndedAtUnixMs,
      graphPeak,
      bandCount: lease.bandCount,
      source: lease.source,
      measuredFrames: during.length + after.length,
      spokenFrames: during.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      peak: during.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
      postEndFrames: after.length,
      postEndSpanMs: after.length > 1 ? postEndLastAt - postEndFirstAt : 0,
      postEndElapsedMs: after.length ? postEndLastAt - endedAt : 0,
      postEndPeak: after.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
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

async function testHtmlAudioElement() {
  const pcm = window.acceptancePcm;
  const runtime = window.__TAURI_INTERNALS__;
  const event = "consilium://app-audio";
  const frames = [];
  const wav = new ArrayBuffer(44 + pcm.length * 2);
  const view = new DataView(wav);
  const write = (offset, text) => {
    for (let index = 0; index < text.length; index++) view.setUint8(offset + index, text.charCodeAt(index));
  };
  write(0, "RIFF");
  view.setUint32(4, 36 + pcm.length * 2, true);
  write(8, "WAVEfmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, 16000, true);
  view.setUint32(28, 32000, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  write(36, "data");
  view.setUint32(40, pcm.length * 2, true);
  for (let index = 0; index < pcm.length; index++) {
    const sample = Math.max(-1, Math.min(1, pcm[index]));
    view.setInt16(44 + index * 2, sample < 0 ? sample * 32768 : sample * 32767, true);
  }

  const url = URL.createObjectURL(new Blob([wav], { type: "audio/wav" }));
  const audio = new Audio(url);
  audio.preload = "auto";
  let eventId;
  let lease;
  let progress;
  let playedSeconds = 0;
  let started = false;
  let ended = false;
  let endedAt;
  let postEndStart;
  let playbackStartedAtUnixMs;
  let playbackEndedAtUnixMs;
  let playbackError = null;
  try {
    const callback = runtime.transformCallback(({ payload }) => frames.push({
      ...payload, receivedAt: performance.now(),
    }));
    eventId = await runtime.invoke("plugin:event|listen", {
      event, handler: callback, target: { kind: "Any" },
    });
    lease = await runtime.invoke("start_app_audio_visualizer");
    audio.addEventListener("playing", () => {
      started = true;
      playbackStartedAtUnixMs = Date.now();
    }, { once: true });
    progress = setInterval(() => { playedSeconds = Math.max(playedSeconds, audio.currentTime); }, 25);
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("HTMLAudioElement playback timed out")), 30_000);
      audio.addEventListener("ended", () => {
        clearTimeout(timer);
        playedSeconds = Math.max(playedSeconds, audio.currentTime);
        ended = true;
        playbackEndedAtUnixMs = Date.now();
        endedAt = performance.now();
        postEndStart = frames.length;
        resolve();
      }, { once: true });
      audio.addEventListener("error", () => {
        clearTimeout(timer);
        reject(new Error("HTMLAudioElement could not play the local blob fixture"));
      }, { once: true });
      void audio.play().catch((error) => {
        clearTimeout(timer);
        reject(error);
      });
    }).catch((error) => {
      playbackError = error instanceof Error ? error.message : String(error);
    });
    if (ended) await new Promise((resolve) => setTimeout(resolve, 900));
    const during = frames.slice(0, postEndStart ?? frames.length)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const after = frames.slice(postEndStart ?? frames.length)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const postEndFirstAt = after.at(0)?.receivedAt;
    const postEndLastAt = after.at(-1)?.receivedAt;
    return {
      started,
      ended,
      playbackError,
      playbackStartedAtUnixMs,
      playbackEndedAtUnixMs,
      duration: audio.duration,
      playedSeconds,
      bandCount: lease.bandCount,
      source: lease.source,
      activeBandFrames: during.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      peak: during.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
      postEndFrames: after.length,
      postEndSpanMs: after.length > 1 ? postEndLastAt - postEndFirstAt : 0,
      postEndElapsedMs: after.length ? postEndLastAt - endedAt : 0,
      postEndPeak: after.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
    };
  } finally {
    clearInterval(progress);
    audio.pause();
    audio.removeAttribute("src");
    audio.load();
    URL.revokeObjectURL(url);
    if (lease) await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    if (eventId !== undefined) {
      window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(event, eventId);
      await runtime.invoke("plugin:event|unlisten", { event, eventId });
    }
  }
}

async function testVoiceChat() {
  const runtime = window.__TAURI_INTERNALS__;
  const media = navigator.mediaDevices;
  const original = media.getUserMedia;
  const audioWorkletDescriptor = Object.getOwnPropertyDescriptor(window, "AudioWorkletNode");
  const NativeAudioWorkletNode = window.AudioWorkletNode;
  const streams = [];
  const contexts = [];
  const fixtures = [];
  let createdConversationId;
  let loadedConversationId;
  let voiceConversationId;
  let workletNodeCount = 0;
  let workletChunks = 0;

  const InstrumentedAudioWorkletNode = new Proxy(NativeAudioWorkletNode, {
    construct(Target, args) {
      const node = Reflect.construct(Target, args, Target);
      if (args[1] === "consilium-pcm-capture") {
        workletNodeCount++;
        node.port.addEventListener("message", (event) => {
          if (event.data instanceof Float32Array && event.data.length > 0) workletChunks++;
        });
        node.port.start();
      }
      return node;
    },
  });
  Object.defineProperty(window, "AudioWorkletNode", {
    ...audioWorkletDescriptor,
    value: InstrumentedAudioWorkletNode,
  });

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
    // Keep the stream clock running with silence. The speech fixture starts only after the
    // app's real capture worklet has emitted chunks, proving that the listener is attached.
    const silence = context.createConstantSource();
    silence.offset.value = 0;
    silence.connect(destination);
    await context.resume();
    silence.start();
    const stream = destination.stream;
    streams.push(stream);
    const fixture = { context, player, silence, openedAt: context.currentTime, ended: false };
    fixtures.push(fixture);
    player.addEventListener("ended", () => { fixture.ended = true; }, { once: true });
    return stream;
  };
  const pause = () => new Promise((resolve) => setTimeout(resolve, 80));
  const voiceToggle = () => document.querySelector("button.voice-toggle");
  try {
    let conversationsBefore;
    let previousActive;
    let previousConversation;
    // The sidebar can paint its initially active row before that conversation's events finish
    // loading. First identify that row against the backend list, then use a rendered system note
    // below to prove that the old conversation itself is present before switching away from it.
    for (let i = 0; i < 125 && !previousConversation; i++) {
      conversationsBefore = await runtime.invoke("list_conversations");
      previousActive = document.querySelector(".conv.active");
      const matches = previousActive
        ? conversationsBefore.filter(({ title }) => title === previousActive.title)
        : [];
      if (matches.length > 1) {
        throw new Error("The previous active conversation could not be identified unambiguously");
      }
      previousConversation = matches[0];
      if (!previousConversation) await pause();
    }
    if (!previousActive) throw new Error("The previous conversation is not visibly active");
    if (!previousConversation) throw new Error("The previous active conversation did not finish loading");
    const previousIds = new Set(conversationsBefore.map(({ id }) => id));
    // Add a harmless note to the old chat so its removal proves that the new chat's events have
    // rendered. The active sidebar button alone changes before load_conversation necessarily wins.
    const previousEvents = await runtime.invoke("load_conversation", { id: previousConversation.id });
    const sentinelEvent = await runtime.invoke("set_voice", { id: previousConversation.id, on: false });
    const previousMatchingSentinels = previousEvents.filter(({ sender, kind, text }) =>
      sender === sentinelEvent.sender && kind === sentinelEvent.kind && text === sentinelEvent.text).length;
    let previousSystemSentinel;
    for (let i = 0; i < 125 && !previousSystemSentinel; i++) {
      const matchingSentinels = [...document.querySelectorAll(".messages .note.note-system")]
        .filter((note) => note.textContent.includes(sentinelEvent.text));
      if (matchingSentinels.length > previousMatchingSentinels) {
        previousSystemSentinel = matchingSentinels.at(-1);
      }
      if (!previousSystemSentinel) await pause();
    }
    if (!previousSystemSentinel) throw new Error("The previous-chat system sentinel did not render");

    const newChat = [...document.querySelectorAll("button")]
      .find((button) => button.textContent.trim() === "+ New conversation");
    if (!newChat) throw new Error("New conversation control is missing");
    newChat.click();
    let createdConversation;
    for (let i = 0; i < 250 && !createdConversation; i++) {
      const listed = await runtime.invoke("list_conversations");
      const added = listed.filter(({ id }) => !previousIds.has(id));
      if (added.length > 1) throw new Error("More than one conversation appeared during the acceptance test");
      createdConversation = added[0];
      if (!createdConversation) await pause();
    }
    createdConversationId = createdConversation?.id;
    for (let i = 0; i < 250 && loadedConversationId !== createdConversationId; i++) {
      const active = document.querySelector(".conv.active");
      if (active && active !== previousActive && active.title === createdConversation?.title
          && !previousSystemSentinel.isConnected) {
        loadedConversationId = createdConversationId;
        break;
      }
      await pause();
    }
    if (!createdConversationId) throw new Error("The new conversation did not appear in list_conversations");
    if (loadedConversationId !== createdConversationId) {
      throw new Error("The created conversation did not finish rendering after the previous chat");
    }
    if (!voiceToggle() || voiceToggle().disabled) throw new Error("Voice chat cannot be enabled");
    voiceToggle().click();
    for (let i = 0; i < 250 && voiceConversationId !== createdConversationId; i++) {
      const loaded = await runtime.invoke("load_conversation", { id: createdConversationId });
      const voiceEvent = [...loaded].reverse().find(({ sender, kind, text }) =>
        sender === "consilium" && kind === "system" && text.startsWith("Voice chat is on"));
      if (voiceEvent) voiceConversationId = createdConversationId;
      if (voiceConversationId !== createdConversationId) await pause();
    }
    if (voiceConversationId !== createdConversationId) {
      throw new Error("Voice chat was not persisted in the newly loaded conversation");
    }
    for (let i = 0; i < 250; i++) {
      const fixture = fixtures[0];
      if (fixture && workletChunks >= 2 && fixture.context.currentTime - fixture.openedAt >= 0.25) break;
      const status = document.querySelector(".voice-heard[role='status']")?.textContent;
      if (status?.startsWith("Local dictation:")) throw new Error(status.trim());
      await pause();
    }
    const fixture = fixtures[0];
    if (!fixture || workletChunks < 2) throw new Error("The real microphone worklet did not emit capture chunks");
    const captureClockAdvancedMs = (fixture.context.currentTime - fixture.openedAt) * 1000;
    if (captureClockAdvancedMs < 250) throw new Error("The fixture AudioContext clock did not advance");
    const workletChunksBeforeFixture = workletChunks;
    const fixtureStartedAtUnixMs = Date.now();
    fixture.player.start(fixture.context.currentTime + 0.05);
    let drewSpeech = false;
    let posted;
    let dictationStatus;
    const observe = () => {
      const canvas = drewSpeech ? null : document.querySelector(".voice-viz.user canvas");
      if (canvas) {
        const row = canvas.getContext("2d").getImageData(0, 10, canvas.width, 1).data;
        drewSpeech ||= row.some((value, index) => index % 4 === 3 && value > 0);
      }
      const status = document.querySelector(".voice-heard[role='status']")?.textContent;
      if (status?.startsWith("Local dictation:")) throw new Error(status.trim());
      dictationStatus = document.querySelector(".voice-heard")?.textContent?.trim();
      posted ||= [...document.querySelectorAll("article.msg.from-human")]
        .map((article) => article.textContent)
        .find((text) => /the council verified the transcription/i.test(text));
    };
    const playbackDeadline = Date.now() + 30_000;
    while (!fixture.ended && Date.now() < playbackDeadline) {
      observe();
      if (!fixture.ended) await pause();
    }
    if (!fixture.ended) throw new Error("The microphone fixture did not finish playing");
    const fixtureEndedAtUnixMs = Date.now();
    const inferenceDeadline = fixtureEndedAtUnixMs + 120_000;
    while (!posted && Date.now() < inferenceDeadline) {
      observe();
      if (!posted) await pause();
    }
    voiceToggle().click();
    for (let i = 0; i < 30 && streams.some((stream) => stream.active); i++) await pause();
    return {
      createdConversationId,
      loadedConversationId,
      voiceConversationId,
      posted: Boolean(posted),
      drewSpeech,
      dictationStatus,
      captureCount: streams.length,
      captureClosed: streams.every((stream) => !stream.active),
      workletNodeCount,
      workletChunksBeforeFixture,
      captureClockAdvancedMs,
      fixtureStartedAtUnixMs,
      fixtureEndedAtUnixMs,
      inferenceWaitMs: Date.now() - fixtureEndedAtUnixMs,
    };
  } finally {
    if (voiceToggle()?.classList.contains("on")) voiceToggle().click();
    media.getUserMedia = original;
    if (audioWorkletDescriptor) Object.defineProperty(window, "AudioWorkletNode", audioWorkletDescriptor);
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
  let endedAt;
  let postEndStart;
  let playbackStartedAtUnixMs;
  let playbackEndedAtUnixMs;
  speech.speak = function (next) {
    utterance = next;
    next.addEventListener("start", () => {
      started = true;
      playbackStartedAtUnixMs = Date.now();
    }, { once: true });
    next.addEventListener("end", () => {
      finished = true;
      playbackEndedAtUnixMs = Date.now();
      endedAt = performance.now();
      postEndStart = frames.length;
    }, { once: true });
    next.addEventListener("error", (event) => { error = event.error; }, { once: true });
    return speak.call(this, next);
  };
  try {
    const preview = [...document.querySelectorAll(".modal button")].find((button) => button.title === previewTitle);
    if (!preview) throw new Error("The installed local-preview button disappeared");
    const callback = runtime.transformCallback(({ payload }) => frames.push({
      ...payload, receivedAt: performance.now(),
    }));
    eventId = await runtime.invoke("plugin:event|listen", {
      event, handler: callback, target: { kind: "Any" },
    });
    lease = await runtime.invoke("start_app_audio_visualizer");
    preview.click();
    for (let i = 0; i < 80 && !finished && !error; i++) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    if (finished) await new Promise((resolve) => setTimeout(resolve, 900));
    const during = frames.slice(0, postEndStart ?? frames.length)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const after = frames.slice(postEndStart ?? frames.length)
      .filter(({ leaseId, state }) => leaseId === lease.leaseId && state === "running");
    const postEndFirstAt = after.at(0)?.receivedAt;
    const postEndLastAt = after.at(-1)?.receivedAt;
    return {
      started,
      finished,
      playbackError: error ? "System read-aloud failed: " + error : null,
      playbackStartedAtUnixMs,
      playbackEndedAtUnixMs,
      voice: utterance?.voice?.name ?? null,
      local: utterance?.voice?.localService ?? false,
      activeFrames: during.filter(({ peak }) => peak > 0.002).length,
      activeBandFrames: during.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      postEndFrames: after.length,
      postEndSpanMs: after.length > 1 ? postEndLastAt - postEndFirstAt : 0,
      postEndElapsedMs: after.length ? postEndLastAt - endedAt : 0,
      postEndPeak: after.reduce((highest, frame) => Math.max(highest, frame.peak), 0),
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
    const record = evidence.checks[name] = { passed: false };
    const saveResult = (result) => { record.result = result; };
    try {
      const result = await run(saveResult);
      if (record.result === undefined && result !== undefined) record.result = result;
      record.passed = true;
    } catch (error) {
      console.log(name + " did not pass:", error.message);
      record.error = error.message;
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
    await check("Installed Whisper fixture", async (saveResult) => {
      const transcript = await evaluate(testInstalledWhisper, [], 180_000);
      saveResult(transcript);
      assert.match(transcript.text.toLowerCase(), /the council verified the transcription/);
      console.log("Verified local Whisper transcription in installed Windows Consilium:", transcript.text);
      return transcript;
    });
    await check("Installed voice chat", async (saveResult) => {
      const reduce = process.env.CHECK_REDUCED_MOTION === "true";
      if (reduce) {
        await command("Emulation.setEmulatedMedia", {
          features: [{ name: "prefers-reduced-motion", value: "reduce" }],
        }, 10_000);
        assert.equal(await evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches), true);
      }
      const microphone = await evaluate(testVoiceChat, [], 240_000);
      const result = { ...microphone, reducedMotion: reduce };
      saveResult(result);
      console.log("Microphone diagnostics:", JSON.stringify(microphone));
      assert.ok(microphone.createdConversationId, JSON.stringify(microphone));
      assert.equal(microphone.loadedConversationId, microphone.createdConversationId);
      assert.equal(microphone.voiceConversationId, microphone.createdConversationId);
      assert.equal(microphone.captureCount, 1);
      assert.equal(microphone.captureClosed, true);
      assert.equal(microphone.workletNodeCount, 1);
      assert.ok(microphone.workletChunksBeforeFixture >= 2, JSON.stringify(microphone));
      assert.ok(microphone.captureClockAdvancedMs >= 250, JSON.stringify(microphone));
      assert.equal(microphone.posted, true);
      assert.equal(microphone.drewSpeech, true);
      console.log("Verified one shared microphone capture drove both the meter and a transcribed chat message, then closed.",
        reduce ? "(Reduced motion enabled.)" : "");
      return result;
    });
    await check("Installed local read-aloud", async (saveResult) => {
      const previewTitle = await evaluate(openVoiceSettings);
      const readAloud = await evaluate(testLocalReadAloud, [previewTitle]);
      saveResult(readAloud);
      console.log("Local read-aloud diagnostics:", JSON.stringify(readAloud));
      assert.equal(readAloud.playbackError, null, JSON.stringify(readAloud));
      assert.ok(readAloud.started && readAloud.finished && readAloud.local, JSON.stringify(readAloud));
      assert.ok(readAloud.activeFrames >= 2, JSON.stringify(readAloud));
      assert.ok(readAloud.activeBandFrames >= 2, JSON.stringify(readAloud));
      assert.ok(readAloud.postEndFrames >= 4 && readAloud.postEndSpanMs >= 500, JSON.stringify(readAloud));
      assert.ok(readAloud.postEndPeak < 0.002, JSON.stringify(readAloud));
      console.log("Verified the installed Settings preview selected a local voice and produced measured speech:", readAloud.voice);
      return readAloud;
    });
    await check("HTMLAudioElement and WASAPI playback", async (saveResult) => {
      const result = await evaluate(testHtmlAudioElement);
      saveResult(result);
      console.log("HTMLAudioElement diagnostics:", JSON.stringify(result));
      assert.equal(result.playbackError, null, JSON.stringify(result));
      assert.ok(result.started && result.ended, JSON.stringify(result));
      assert.ok(Number.isFinite(result.duration) && result.playedSeconds >= 0.5, JSON.stringify(result));
      assert.equal(result.bandCount, 24);
      assert.equal(result.source, "app-process-tree");
      assert.ok(result.activeBandFrames >= 2, JSON.stringify(result));
      assert.ok(result.postEndFrames >= 4 && result.postEndSpanMs >= 500, JSON.stringify(result));
      assert.ok(result.postEndPeak < 0.002, JSON.stringify(result));
      console.log("Verified blob-backed HTMLAudioElement playback, native bands, and fresh post-playback silence.");
      return result;
    });
    await check("Web Audio and WASAPI playback", async (saveResult) => {
      const result = await evaluate(testInstalledAudio);
      saveResult(result);
      console.log("Playback diagnostics:", JSON.stringify(result));
      assert.equal(result.bandCount, 24);
      assert.equal(result.source, "app-process-tree");
      assert.equal(result.stopped, true);
      assert.equal(result.stoppedAgain, false);
      assert.ok(result.spokenFrames >= 2, JSON.stringify(result));
      assert.ok(result.postEndFrames >= 4 && result.postEndSpanMs >= 500, JSON.stringify(result));
      assert.ok(result.postEndPeak < 0.002, JSON.stringify(result));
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
