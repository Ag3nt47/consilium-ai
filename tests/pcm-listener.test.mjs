import test from "node:test";
import assert from "node:assert/strict";
import { createPcmListener } from "../src/pcm-listener.mjs";

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}
const tick = () => new Promise((resolve) => setImmediate(resolve));

function fixture({ permission, loading, inference } = {}) {
  const calls = {
    acquired: 0, released: 0, nodes: 0,
    speech: 0, requests: [], cancelled: [], texts: [], errors: [],
  };
  const track = new EventTarget();
  track.readyState = "live";
  const node = {
    port: { onmessage: null, close() {} },
    connect() {}, disconnect() {},
  };
  const context = {
    sampleRate: 16000,
    destination: {},
    audioWorklet: { addModule: async () => { await loading; } },
    createMediaStreamSource: () => ({ connect() {}, disconnect() {} }),
    createGain: () => ({ gain: { value: 1 }, connect() {}, disconnect() {} }),
    resume: async () => {},
  };
  let released = false;
  const lease = {
    stream: { getAudioTracks: () => [track] },
    context,
    release() {
      if (!released) { released = true; calls.released++; }
    },
  };
  let sequence = 0;
  const listener = createPcmListener({
    microphone: {
      acquire: async () => {
        calls.acquired++;
        await permission;
        return lease;
      },
    },
    workletUrl: "capture.js",
    createNode: () => { calls.nodes++; return node; },
    requestId: () => `pcm-test-${++sequence}`,
    transcribe: (id, samples, sampleRate) => {
      calls.requests.push({ id, samples, sampleRate });
      return inference ?? Promise.resolve({ request_id: id, text: " hello " });
    },
    cancel: async (id) => { calls.cancelled.push(id); return true; },
  }, {
    onSpeechStart: () => { calls.speech++; },
    onTranscript: (text) => { calls.texts.push(text); },
    onError: (message) => { calls.errors.push(message); },
  });

  function utterance() {
    const samples = new Float32Array(16000);
    samples.fill(0.1, 0, 3200);
    node.port.onmessage?.({ data: samples });
  }

  return { listener, calls, lease, track, node, utterance };
}

test("one capture sends bounded PCM and delivers the matching transcript", async () => {
  const f = fixture();
  const first = f.listener.start();
  assert.equal(f.listener.start(), first);
  assert.equal(await first, true);
  assert.equal(f.calls.acquired, 1);
  f.utterance();
  await tick();
  assert.equal(f.calls.speech, 1);
  assert.equal(f.calls.requests.length, 1);
  assert.equal(f.calls.requests[0].sampleRate, 16000);
  assert.ok(f.calls.requests[0].samples.length <= 160000);
  assert.deepEqual(f.calls.texts, ["hello"]);
  f.listener.stop();
  f.listener.stop();
  assert.equal(f.calls.released, 1);
  assert.deepEqual(f.calls.errors, []);
});

test("stopping while permission is pending releases a late capture", async () => {
  const permission = deferred();
  const f = fixture({ permission: permission.promise });
  const ready = f.listener.start();
  f.listener.stop();
  permission.resolve();
  assert.equal(await ready, false);
  assert.equal(f.calls.released, 1);
  assert.equal(f.calls.nodes, 0);
  assert.deepEqual(f.calls.errors, []);
});

test("stopping during worklet loading cannot attach a late audio graph", async () => {
  const loading = deferred();
  const f = fixture({ loading: loading.promise });
  const ready = f.listener.start();
  await tick();
  f.listener.stop();
  loading.resolve();
  assert.equal(await ready, false);
  assert.equal(f.calls.released, 1);
  assert.equal(f.calls.nodes, 0);
});

test("stop cancels only its request and ignores a late transcript", async () => {
  const inference = deferred();
  const f = fixture({ inference: inference.promise });
  await f.listener.start();
  f.utterance();
  assert.equal(f.calls.requests.length, 1);
  f.listener.stop();
  assert.deepEqual(f.calls.cancelled, ["pcm-test-1"]);
  inference.resolve({ request_id: "pcm-test-1", text: "too late" });
  await tick();
  assert.deepEqual(f.calls.texts, []);
  assert.deepEqual(f.calls.errors, []);
  assert.equal(f.calls.released, 1);
});

test("transcription backlog is bounded and stops with a visible error", async () => {
  const inference = deferred();
  const f = fixture({ inference: inference.promise });
  await f.listener.start();
  for (let i = 0; i < 4; i++) f.utterance();
  assert.equal(f.calls.requests.length, 1);
  assert.equal(f.listener.running, false);
  assert.equal(f.calls.released, 1);
  assert.equal(f.calls.errors.length, 1);
  assert.match(f.calls.errors[0], /cannot keep up/);
  assert.deepEqual(f.calls.cancelled, ["pcm-test-1"]);
  inference.resolve({ request_id: "pcm-test-1", text: "discarded" });
  await tick();
  assert.deepEqual(f.calls.texts, []);
});

test("microphone loss releases the lease and rejects further samples", async () => {
  const f = fixture();
  await f.listener.start();
  f.track.readyState = "ended";
  f.track.dispatchEvent(new Event("ended"));
  f.utterance();
  assert.equal(f.listener.running, false);
  assert.equal(f.calls.released, 1);
  assert.equal(f.calls.requests.length, 0);
  assert.match(f.calls.errors[0], /disconnected/);
});

test("an unexpected response cannot deliver another request's text", async () => {
  const f = fixture({
    inference: Promise.resolve({ request_id: "someone-else", text: "wrong" }),
  });
  await f.listener.start();
  f.utterance();
  await tick();
  assert.equal(f.listener.running, false);
  assert.deepEqual(f.calls.texts, []);
  assert.match(f.calls.errors[0], /unexpected response/);
});

test("a transcription failure releases capture and reports the failure once", async () => {
  const inference = deferred();
  const f = fixture({ inference: inference.promise });
  await f.listener.start();
  f.utterance();
  inference.reject(new Error("Model unavailable"));
  await tick();
  assert.equal(f.listener.running, false);
  assert.equal(f.calls.released, 1);
  assert.deepEqual(f.calls.errors, ["Model unavailable"]);
});
