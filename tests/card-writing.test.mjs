import assert from "node:assert/strict";
import test from "node:test";
import { CARD_WRITING_STEP_MS, NETRUNNER_CONTENT_START_MS, NETRUNNER_REVEAL_ACTIVE_MS, cardWritingFrames, commonWritingPrefix, netrunnerNestedWritingDelay, nextCardWritingFrame } from "../src/card-writing.mjs";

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

test("the writing head continues from the previous Unicode-safe prefix as tokens arrive", () => {
  assert.equal(nextCardWritingFrame("a💡", "a💡\n b"), "a💡\n");
  assert.equal(nextCardWritingFrame("a💡\n", "a💡\n b!"), "a💡\n ");
  assert.equal(commonWritingPrefix("a💡", "a💫"), "a");
  assert.equal(nextCardWritingFrame("done", "done"), "done");
});

test("Netrunner text starts only after the line sweep and box expansion, including nested cards", () => {
  assert.equal(NETRUNNER_CONTENT_START_MS, 800);
  assert.equal(netrunnerNestedWritingDelay(0), 1600);
  assert.equal(netrunnerNestedWritingDelay(3), 1672);
  assert.equal(netrunnerNestedWritingDelay(10), 1720);
  assert.ok(NETRUNNER_REVEAL_ACTIVE_MS > netrunnerNestedWritingDelay(10) + 18 * CARD_WRITING_STEP_MS,
    "the parent reveal remains active until the last nested writer has finished");
});
