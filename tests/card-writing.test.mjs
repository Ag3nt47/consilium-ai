import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { CARD_WRITING_STEP_MS, NETRUNNER_CONTENT_START_MS, NETRUNNER_REVEAL_ACTIVE_MS, advanceCardWriting, cardWritingFrames, commonWritingPrefix, netrunnerNestedWritingDelay, nextCardWritingFrame, writingStepsDue } from "../src/card-writing.mjs";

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

/** Run the card writer with a timer that fires `late` ms after each frame is due. */
function writeWithLateTimers(text, late) {
  let shown = "";
  let dueAt = 0;
  let now = 0;
  let timers = 0;
  while (shown !== text) {
    now = Math.max(now, dueAt) + late;
    ({ shown, dueAt } = advanceCardWriting(shown, text, dueAt, now));
    timers++;
    assert.ok(timers <= 18, "the writer never needs more timers than it has frames");
  }
  return { finishedAt: now, timers };
}

test("a prompt timer writes one frame at a time, exactly as before", () => {
  const text = "command and files ".repeat(40);
  assert.equal(writingStepsDue(1_000, 1_000), 1);
  assert.equal(writingStepsDue(1_000, 1_030), 1);
  assert.equal(writingStepsDue(1_000, 990), 1, "an early timer still writes its frame");
  let shown = "";
  let dueAt = 0;
  for (const frame of cardWritingFrames(text)) {
    const next = advanceCardWriting(shown, text, dueAt, dueAt + 2);
    assert.equal(next.shown, frame);
    assert.equal(next.dueAt, dueAt + 2 + CARD_WRITING_STEP_MS, "the next frame follows this one by 31 ms");
    ({ shown, dueAt } = next);
  }
  assert.equal(writeWithLateTimers(text, 2).timers, 18);
});

test("late timers on a busy window write the frames they missed, so the text finishes on the clock", () => {
  const text = "command and files ".repeat(40);
  const whole = 18 * CARD_WRITING_STEP_MS;
  assert.equal(writingStepsDue(1_000, 1_000 + 3 * CARD_WRITING_STEP_MS + 5), 4);
  for (const late of [80, 150, 400]) {
    const { finishedAt, timers } = writeWithLateTimers(text, late);
    assert.ok(finishedAt <= whole + 2 * late, `timers ${late} ms late finish within two late timers of the intended ${whole} ms`);
    assert.ok(finishedAt < 18 * (CARD_WRITING_STEP_MS + late) / 2, "and far sooner than one late timer for every frame");
    assert.ok(timers < 18);
  }
  assert.equal(nextCardWritingFrame("", text, 40), text, "a long stall ends on the whole text, never past it");
  assert.equal(nextCardWritingFrame("a💡", "a💡\n b!", 2), "a💡\n ", "missed frames keep Unicode code points whole");
});

test("the card and Explainability writers both keep to the clock", () => {
  const typed = readFileSync(new URL("../src/typed.tsx", import.meta.url), "utf8");
  assert.match(typed, /advanceCardWriting\(visible\.current, target\.current, due\.current, now\)/);
  assert.match(typed, /window\.setTimeout\(tick, Math\.max\(0, due\.current - now\)\)/);
  assert.match(typed, /writingStepsDue\(due, performance\.now\(\), 35\)/);
  assert.doesNotMatch(typed, /setTimeout\(tick, CARD_WRITING_STEP_MS\)/, "one timer per frame fell behind under load");
});
