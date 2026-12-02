import assert from "node:assert/strict";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

const [, , port, file] = process.argv;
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

try {
  await waitForAppBridge();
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
  const transcript = await evaluate(testInstalledWhisper, [], 180_000);
  assert.match(transcript.text.toLowerCase(), /the council verified the transcription/);
  console.log("Verified local Whisper transcription in installed Windows Consilium:", transcript.text);
} finally {
  socket.close();
}
