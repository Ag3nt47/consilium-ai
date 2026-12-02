import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";

const source = await readFile(
  new URL("../src/pcm-capture.worklet.js", import.meta.url), "utf8",
);

function processor() {
  let Constructor;
  const messages = [];
  vm.runInNewContext(source, {
    AudioWorkletProcessor: class {
      port = { postMessage(samples) { messages.push(samples); } };
    },
    registerProcessor(name, value) {
      assert.equal(name, "consilium-pcm-capture");
      Constructor = value;
    },
  });
  return { node: new Constructor(), messages };
}

test("capture downmixes stereo while every speaker output remains silent", () => {
  const { node, messages } = processor();
  for (let i = 0; i < 16; i++) {
    const left = new Float32Array(128).fill(0.4);
    const right = new Float32Array(128);
    const output = new Float32Array(128).fill(1);
    assert.equal(node.process([[left, right]], [[output]]), true);
    assert.ok(output.every((value) => value === 0));
  }
  assert.equal(messages.length, 1);
  assert.equal(messages[0].length, 2048);
  assert.ok(messages[0].every((value) => Math.abs(value - 0.2) < 0.00001));
});

test("capture clamps invalid samples and preserves previously emitted buffers", () => {
  const { node, messages } = processor();
  const invalid = new Float32Array([NaN, Infinity, -Infinity, 2, -2]);
  node.process([[invalid]], []);
  node.process([[new Float32Array(2043).fill(0.25)]], []);
  assert.deepEqual(Array.from(messages[0].slice(0, 5)), [0, 0, 0, 1, -1]);
  node.process([[new Float32Array(2048).fill(0.75)]], []);
  assert.equal(messages.length, 2);
  assert.equal(messages[0][100], 0.25);
  assert.equal(messages[1][100], 0.75);
});
