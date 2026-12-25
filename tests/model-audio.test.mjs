import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { SAMPLE_RATE, encodeWav, eventsBetween, musicSeconds, noiseSamples, noteFrequency } from "../src/model-audio.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const text = (bytes, at, length) => String.fromCharCode(...bytes.subarray(at, at + length));
const view = (bytes) => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
const samples = (bytes) => { const data = view(bytes); return Array.from({ length: (bytes.length - 44) / 2 }, (_, index) => data.getInt16(44 + index * 2, true)); };

test("a note's pitch doubles every twelve notes from the A at 440", () => {
  assert.equal(noteFrequency(69), 440);
  assert.equal(noteFrequency(81), 880);
  assert.equal(noteFrequency(57), 220);
  assert.equal(noteFrequency(21), 27.5);
  assert.ok(Math.abs(noteFrequency(60) - 261.6256) < 1e-4, "middle C");
  assert.ok(Math.abs(noteFrequency(70) / noteFrequency(69) - 2 ** (1 / 12)) < 1e-12);
});

test("one loop of music lasts its beats at its tempo", () => {
  assert.equal(musicSeconds({ beats: 8, tempo: 120 }), 4);
  assert.equal(musicSeconds({ beats: 4, tempo: 60 }), 4);
  assert.equal(musicSeconds({ beats: 1, tempo: 240 }), 0.25);
  assert.equal(musicSeconds({ beats: 80, tempo: 40 }), 120);
});

test("a WAV file has its header, then one 16-bit number for each sample", () => {
  assert.equal(SAMPLE_RATE, 44_100);
  const bytes = encodeWav([Float32Array.from([0, 1, -1, 0.5, -0.5])]);
  assert.ok(bytes instanceof Uint8Array);
  assert.equal(bytes.length, 44 + 5 * 2);
  const data = view(bytes);
  assert.deepEqual([text(bytes, 0, 4), text(bytes, 8, 4), text(bytes, 12, 4), text(bytes, 36, 4)], ["RIFF", "WAVE", "fmt ", "data"]);
  assert.equal(data.getUint32(4, true), bytes.length - 8, "the size after the first eight bytes");
  assert.equal(data.getUint32(16, true), 16, "the format block's size");
  assert.equal(data.getUint16(20, true), 1, "plain samples, not compressed");
  assert.equal(data.getUint16(22, true), 1, "channels");
  assert.equal(data.getUint32(24, true), 44_100, "samples a second");
  assert.equal(data.getUint32(28, true), 44_100 * 2, "bytes a second");
  assert.equal(data.getUint16(32, true), 2, "bytes for one moment of sound");
  assert.equal(data.getUint16(34, true), 16, "bits a sample");
  assert.equal(data.getUint32(40, true), 5 * 2, "the size of the samples");
  assert.deepEqual(samples(bytes), [0, 32767, -32767, 16384, -16383]);

  assert.equal(encodeWav([new Float32Array(0)]).length, 44, "no samples is a header alone");
  assert.equal(view(encodeWav([new Float32Array(0)])).getUint32(40, true), 0);
});

test("a sample louder than the file can hold is clipped, not wrapped round", () => {
  assert.deepEqual(samples(encodeWav([Float32Array.from([2, -3, 1.0001, -1.0001, Infinity, -Infinity])])), [32767, -32767, 32767, -32767, 32767, -32767]);
});

test("two channels are written side by side, one moment at a time", () => {
  const left = Float32Array.from([0.5, -0.5, 0]);
  const right = Float32Array.from([1, -1, 0.25]);
  const bytes = encodeWav([left, right], 48_000);
  const data = view(bytes);
  assert.equal(bytes.length, 44 + 3 * 2 * 2);
  assert.equal(data.getUint32(4, true), bytes.length - 8);
  assert.equal(data.getUint16(22, true), 2, "channels");
  assert.equal(data.getUint32(24, true), 48_000, "samples a second");
  assert.equal(data.getUint32(28, true), 48_000 * 2 * 2, "bytes a second");
  assert.equal(data.getUint16(32, true), 4, "bytes for one moment of sound");
  assert.equal(data.getUint32(40, true), 12);
  assert.deepEqual(samples(bytes), [16384, 32767, -16383, -32767, 0, 8192]);
});

test("noise is the same every time, and stays between -1 and 1", () => {
  const first = noiseSamples();
  assert.ok(first instanceof Float32Array);
  assert.equal(first.length, SAMPLE_RATE, "one second");
  assert.deepEqual(noiseSamples(), first, "a file rendered twice is the same file");
  let low = Infinity, high = -Infinity, sum = 0;
  for (const sample of first) {
    assert.ok(sample >= -1 && sample <= 1);
    low = Math.min(low, sample);
    high = Math.max(high, sample);
    sum += sample;
  }
  // It is noise: it fills the range and leans to neither side.
  assert.ok(low < -0.99 && high > 0.99, `${low} to ${high}`);
  assert.ok(Math.abs(sum / first.length) < 0.02, `mean ${sum / first.length}`);
  assert.ok(new Set(first.subarray(0, 1000)).size > 990);

  assert.equal(noiseSamples(10).length, 10);
  assert.deepEqual(noiseSamples(10), first.subarray(0, 10), "a shorter run is the start of a longer one");
  assert.deepEqual(noiseSamples(64, 7), noiseSamples(64, 7));
  assert.notDeepEqual(noiseSamples(64, 7), noiseSamples(64, 8), "another seed is another noise");
  for (const sample of noiseSamples(5000, 0xffffffff)) assert.ok(sample >= -1 && sample <= 1);
});

const STEPS = [{ at: 0.5, sound: "step" }, { at: 1.5, sound: "roar" }];

test("a clip that plays once fires each of its sounds once", () => {
  const clip = { duration: 2, loop: false, events: STEPS };
  assert.deepEqual(eventsBetween(clip, 0, 2), [{ sound: "step", at: 0.5 }, { sound: "roar", at: 1.5 }]);
  assert.deepEqual(eventsBetween(clip, 0, 100), [{ sound: "step", at: 0.5 }, { sound: "roar", at: 1.5 }]);
  assert.deepEqual(eventsBetween(clip, 2, 100), [], "nothing fires again after its end");
  assert.deepEqual(eventsBetween(clip, 2.4, 2.6), []);
});

test("a clip that loops fires its sounds again each time round", () => {
  const clip = { duration: 2, loop: true, events: STEPS };
  assert.deepEqual(eventsBetween(clip, 0, 2), [{ sound: "step", at: 0.5 }, { sound: "roar", at: 1.5 }]);
  assert.deepEqual(eventsBetween(clip, 0, 6).map((event) => [event.sound, event.at]), [["step", 0.5], ["roar", 1.5], ["step", 2.5], ["roar", 3.5], ["step", 4.5], ["roar", 5.5]]);
  assert.deepEqual(eventsBetween(clip, 2.4, 2.6), [{ sound: "step", at: 2.5 }], "the time given is since the clip started, not since this turn of it");
  assert.deepEqual(eventsBetween(clip, 1.9, 4.1).map((event) => event.at), [2.5, 3.5]);
  assert.deepEqual(eventsBetween(clip, 201, 202), [{ sound: "roar", at: 201.5 }]);

  // A sound at the very start is heard at the start of every turn.
  const start = { duration: 1, loop: true, events: [{ at: 0, sound: "tick" }] };
  assert.deepEqual(eventsBetween(start, 0, 3).map((event) => event.at), [0, 1, 2]);
  assert.deepEqual(eventsBetween(start, 0.9, 1.1), [{ sound: "tick", at: 1 }]);
});

test("the span asked about includes its start and not its end", () => {
  for (const loop of [false, true]) {
    const clip = { duration: 2, loop, events: STEPS };
    assert.deepEqual(eventsBetween(clip, 0, 0.5), [], "an event at the end of a span belongs to the next one");
    assert.deepEqual(eventsBetween(clip, 0.5, 0.6), [{ sound: "step", at: 0.5 }]);
    assert.deepEqual(eventsBetween(clip, 0.4, 0.5), []);
    assert.deepEqual(eventsBetween(clip, 0.5, 0.5), [], "an empty span holds nothing");
    assert.deepEqual(eventsBetween(clip, 1, 0), [], "nor does one that runs backwards");
    assert.deepEqual(eventsBetween({ duration: 2, loop, events: [] }, 0, 10), []);
  }
});

test("drawn frame by frame, no sound is missed and none is heard twice", () => {
  // The card asks about each frame's span in turn, as it adds up the time played.
  for (const [frames, loop, expected] of [[30, true, 6], [60, true, 6], [144, true, 6], [7, true, 6], [30, false, 2], [144, false, 2]]) {
    const clip = { duration: 2, loop, events: STEPS };
    const heard = [];
    let played = 0;
    while (played < 6) {
      const before = played;
      played = Math.min(6, played + 1 / frames);
      heard.push(...eventsBetween(clip, before, played));
    }
    assert.equal(heard.length, expected, `${frames} frames a second, ${loop ? "looping" : "once"}`);
    assert.deepEqual(heard.map((event) => event.sound), Array.from({ length: expected }, (_, index) => (index % 2 ? "roar" : "step")));
  }
});

test("a model's sound is made here from numbers: the engine loads no file and no address", () => {
  const engine = read("../src/model-audio.mjs");
  assert.doesNotMatch(engine, /fetch\(|XMLHttpRequest|\bimport\(|new Audio\(|decodeAudioData|createMediaElementSource|https?:|\.src\s*=/);
});
