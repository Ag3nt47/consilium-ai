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
for (let tries = 0; tries < 40 && !target; tries++) {
  const response = await fetch("http://127.0.0.1:" + port + "/json/list", {
    signal: AbortSignal.timeout(1000),
  }).catch(() => null);
  const pages = response?.ok ? await response.json() : [];
  target = pages.find(({ type, url }) => type === "page" && /^https?:\/\/tauri\.localhost(?:\/|$)/.test(url));
  if (!target) await sleep(250);
}
assert.ok(target, "the isolated installed Consilium webview did not appear");
const address = new URL(target.webSocketDebuggerUrl);
assert.ok(address.protocol === "ws:" && ["127.0.0.1", "localhost"].includes(address.hostname) && address.port === port);
const socket = new WebSocket(address);
await once(socket, "open", { signal: AbortSignal.timeout(10_000) });

async function testInstalledAudio(pcm) {
  const runtime = window.__TAURI_INTERNALS__;
  const event = "consilium://app-audio";
  const frames = [];
  const context = new AudioContext();
  let eventId;
  let lease;
  try {
    await context.resume();
    await runtime.invoke("transcription_install_model");
    const completed = await runtime.invoke("transcribe_pcm", {
      requestId: "hosted-windows-speech", samples: pcm, sampleRate: 16000,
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
    return {
      text: completed.text,
      bandCount: lease.bandCount,
      source: lease.source,
      measuredFrames: measured.length,
      spokenFrames: measured.filter(({ peak, bands }) => peak > 0.002 &&
        bands.length === 24 && bands.some((band) => band > 0.05)).length,
      lastPeak: measured.at(-1)?.peak ?? null,
    };
  } finally {
    await context.close().catch(() => {});
    if (lease) await runtime.invoke("stop_app_audio_visualizer", { leaseId: lease.leaseId });
    if (eventId !== undefined) {
      window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener(event, eventId);
      await runtime.invoke("plugin:event|unlisten", { event, eventId });
    }
  }
}

let result;
try {
  result = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("installed audio check timed out")), 180_000);
    socket.addEventListener("message", ({ data }) => {
      const reply = JSON.parse(data);
      if (reply.id !== 1) return;
      clearTimeout(timer);
      const exception = reply.result?.exceptionDetails;
      if (reply.error || exception) {
        reject(new Error(reply.error?.message ?? exception.exception?.description ?? exception.text));
      } else {
        resolve(reply.result.result.value);
      }
    });
    socket.send(JSON.stringify({
      id: 1,
      method: "Runtime.evaluate",
      params: {
        expression: "(" + testInstalledAudio.toString() + ")(" + JSON.stringify(samples) + ")",
        awaitPromise: true, returnByValue: true, userGesture: true,
      },
    }));
  });
} finally {
  socket.close();
}
assert.match(result.text.toLowerCase(), /the council verified the transcription/);
assert.equal(result.bandCount, 24);
assert.equal(result.source, "app-process-tree");
assert.ok(result.spokenFrames >= 2, JSON.stringify(result));
assert.ok(result.lastPeak !== null && result.lastPeak < 0.002, JSON.stringify(result));
console.log("Verified local Whisper transcription in installed Windows Consilium:", result.text);
console.log("Verified measured app speech followed by silence:", result.spokenFrames, "active frames");
