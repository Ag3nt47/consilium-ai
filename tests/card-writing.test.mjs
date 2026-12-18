import assert from "node:assert/strict";
import test from "node:test";
import { CARD_WRITING_STEP_MS, cardWritingFrames } from "../src/card-writing.mjs";

test("card writing has its own 31 ms cadence with at most 18 frames", () => {
  const text = "command and files ".repeat(40);
  const frames = cardWritingFrames(text);
  assert.equal(CARD_WRITING_STEP_MS, 31);
  assert.ok(frames.length <= 18);
  assert.equal(frames.at(-1), text);
  assert.ok(frames.every((frame, index) => text.startsWith(frame)
    && (index === 0 || frame.length > frames[index - 1].length)));
});

test("short card text reveals one code point at a time and preserves code whitespace", () => {
  assert.deepEqual(cardWritingFrames("a💡\n b"), ["a", "a💡", "a💡\n", "a💡\n ", "a💡\n b"]);
  assert.deepEqual(cardWritingFrames(""), []);
});
