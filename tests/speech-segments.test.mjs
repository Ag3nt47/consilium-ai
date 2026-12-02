import test from "node:test";
import assert from "node:assert/strict";
import { createSpeechSegmenter } from "../src/speech-segments.mjs";

const rate = 16000;
const pcm = (ms, value = 0) => new Float32Array(rate * ms / 1000).fill(value);
const make = (options = {}) => createSpeechSegmenter({ sampleRate: rate, ...options });
const segments = (events) => events.filter((event) => event.type === "segment");

function join(...parts) {
  const result = new Float32Array(parts.reduce((size, part) => size + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    result.set(part, offset);
    offset += part.length;
  }
  return result;
}

test("silence produces neither speech activity nor a transcript request", () => {
  assert.deepEqual(make().push(pcm(3000)), []);
});

test("sustained speech starts activity and closes after a pause", () => {
  const events = make().push(join(pcm(200), pcm(300, 0.1), pcm(800)));
  assert.equal(events.filter((event) => event.type === "speech-start").length, 1);
  const result = segments(events);
  assert.equal(result.length, 1);
  assert.equal(result[0].reason, "pause");
  assert.equal(result[0].sampleRate, rate);
  assert.ok(result[0].samples.some((value) => value > 0.09));
});

test("a short click is discarded", () => {
  assert.deepEqual(make().push(join(pcm(20, 0.8), pcm(1000))), []);
});

test("input chunk boundaries do not change captured samples", () => {
  const input = join(pcm(200), pcm(300, 0.1), pcm(1000));
  const expected = make().push(input);
  const recorder = make();
  const actual = [];
  const sizes = [13, 511, 77, 2048];
  let offset = 0;
  let index = 0;
  while (offset < input.length) {
    const end = Math.min(input.length, offset + sizes[index++ % sizes.length]);
    actual.push(...recorder.push(input.subarray(offset, end)));
    offset = end;
  }
  assert.deepEqual(actual, expected);
});

test("continuous speech is split at the recording limit", () => {
  const result = segments(make({ maxSeconds: 1 }).push(pcm(3200, 0.1)));
  assert.equal(result.length, 3);
  for (const segment of result) {
    assert.equal(segment.reason, "limit");
    assert.equal(segment.samples.length, rate);
  }
});

test("reset discards speech and partial frames instead of submitting them", () => {
  const recorder = make();
  recorder.push(pcm(200, 0.1));
  recorder.push(new Float32Array(159).fill(0.1));
  recorder.reset();
  assert.deepEqual(recorder.push(pcm(1000)), []);

  const result = segments(recorder.push(join(pcm(200, 0.2), pcm(800))));
  assert.equal(result.length, 1);
  assert.equal(result[0].samples.some((value) => value > 0 && value < 0.15), false);
});

test("captured samples are independent of the caller's reused buffer", () => {
  const recorder = make();
  const input = pcm(200, 0.1);
  recorder.push(input);
  input.fill(0);
  const result = segments(recorder.push(pcm(800)));
  assert.ok(result[0].samples.some((value) => value > 0.09));
});

test("non-finite PCM is rejected without poisoning the next recording", () => {
  const recorder = make();
  assert.throws(() => recorder.push(new Float32Array([NaN])), RangeError);
  const result = segments(recorder.push(join(pcm(200, 0.1), pcm(800))));
  assert.equal(result.length, 1);
});
