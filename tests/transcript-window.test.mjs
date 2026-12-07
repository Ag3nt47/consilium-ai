import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  TRANSCRIPT_SLACK,
  TRANSCRIPT_STEP,
  TRANSCRIPT_WINDOW,
  advanceStart,
  earlierStart,
  initialStart,
  startForIndex,
} from "../src/transcript-window.mjs";

test("a short conversation is drawn whole", () => {
  assert.equal(initialStart(0), 0);
  assert.equal(initialStart(TRANSCRIPT_WINDOW), 0);
});

test("a long conversation opens on its last window of events", () => {
  assert.equal(initialStart(7599), 7599 - TRANSCRIPT_WINDOW);
});

test("a chat that is followed for days never draws more than the window plus its slack", () => {
  let length = 7599;
  let start = initialStart(length);
  let most = 0;
  for (let i = 0; i < 5000; i++) {
    length += 1;
    start = advanceStart(start, length, true);
    most = Math.max(most, length - start);
  }
  assert.ok(most <= TRANSCRIPT_WINDOW + TRANSCRIPT_SLACK, `drew ${most} events`);
  assert.ok(length - start >= TRANSCRIPT_WINDOW, "the newest window is always drawn");
});

test("messages above a reader who scrolled up are never removed", () => {
  const start = initialStart(1000);
  assert.equal(advanceStart(start, 5000, false), start);
});

test("returning to the newest message trims what built up while reading", () => {
  const start = initialStart(1000);
  assert.equal(advanceStart(start, 5000, true), 5000 - TRANSCRIPT_WINDOW);
});

test("a start left over from a longer conversation is replaced", () => {
  assert.equal(advanceStart(7000, 30, true), 0);
  assert.equal(advanceStart(7000, 30, false), 0);
});

test("show earlier steps back and stops at the first message", () => {
  assert.equal(earlierStart(1000), 1000 - TRANSCRIPT_STEP);
  assert.equal(earlierStart(50), 0);
});

test("jumping to an undrawn message draws it with some context", () => {
  assert.equal(startForIndex(500, 300), 292);
  assert.equal(startForIndex(500, 3), 0);
  assert.equal(startForIndex(500, 650), 500, "an already drawn message moves nothing");
  assert.equal(startForIndex(500, -1), 500, "an unknown message moves nothing");
});

test("the chat draws the window and not the whole conversation", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  assert.match(app, /visibleEvents\.map\(\(e\) =>/, "the transcript maps over the drawn window");
  assert.doesNotMatch(app, /\{events\.map\(\(e\) =>/, "the transcript must not draw every event");
  assert.match(app, /setWindowStart\(initialStart\(loaded\.length\)\)/, "opening a conversation sets the window");
});
