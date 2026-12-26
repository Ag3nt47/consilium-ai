import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { FEED_LINES, emptyFeed, isCurrent, nextFeed } from "../src/activity-feed.mjs";

const line = (key, label, more = {}) => ({ key, name: key, nameColor: "#fff", label, detail: undefined, percent: null, at: 0, group: { label: "", color: "" }, ...more });
const shown = (feed) => feed.rows.slice(-FEED_LINES).map((row) => `${row.key}: ${row.text}`);

test("what changed last is at the bottom, and never more than three lines show", () => {
  let feed = nextFeed(emptyFeed, [line("claude", "Thinking"), line("gpt", "Planning")]);
  assert.deepEqual(shown(feed), ["claude: Thinking", "gpt: Planning"]);
  feed = nextFeed(feed, [line("claude", "Editing files"), line("gpt", "Planning")]);
  feed = nextFeed(feed, [line("claude", "Editing files", { detail: "a.ts" }), line("gpt", "Planning")]);
  assert.deepEqual(shown(feed), ["gpt: Planning", "claude: Editing files", "claude: Editing files · a.ts"]);
  assert.equal(feed.rows.length, FEED_LINES + 1, "one more is kept, to be seen moving out");
  assert.deepEqual(feed.rows.map((row) => isCurrent(feed, row)), [false, true, false, true]);
});

test("an AI whose line has moved out is not told again until it does something new", () => {
  const six = ["a", "b", "c", "d", "e", "f"].map((key, at) => line(key, "Thinking", { at }));
  const feed = nextFeed(emptyFeed, six);
  assert.deepEqual(shown(feed), ["d: Thinking", "e: Thinking", "f: Thinking"]);
  assert.equal(nextFeed(feed, six.map((one) => ({ ...one }))), feed, "nothing changed, so nothing is drawn again");
  assert.deepEqual(shown(nextFeed(feed, [line("a", "Writing"), ...six.slice(1)])), ["e: Thinking", "f: Thinking", "a: Writing"]);
});

test("changes that arrive together keep the order they happened in", () => {
  const feed = nextFeed(emptyFeed, [line("claude", "Writing", { at: 20 }), line("gpt", "Reading", { at: 10 })]);
  assert.deepEqual(shown(feed), ["gpt: Reading", "claude: Writing"]);
});

test("a percentage moves in its own row, and an AI that left and came back is told again", () => {
  const start = nextFeed(emptyFeed, [line("gpt", "Build", { percent: 10 }), line("claude", "Thinking")]);
  const later = nextFeed(start, [line("gpt", "Build", { percent: 40 }), line("claude", "Thinking")]);
  assert.deepEqual(later.rows.map((row) => [row.id, row.percent]), [[0, 40], [1, null]]);
  const alone = nextFeed(later, [line("claude", "Thinking")]);
  assert.equal(isCurrent(alone, alone.rows[0]), false, "a finished AI's line is history");
  assert.deepEqual(shown(nextFeed(alone, [line("claude", "Thinking"), line("gpt", "Build")])), ["gpt: Build", "claude: Thinking", "gpt: Build"]);
});

test("the box itself is held to the same number of lines", () => {
  const css = readFileSync(new URL("../src/activity-feed.css", import.meta.url), "utf8");
  assert.match(css, new RegExp(`max-block-size: calc\\(${FEED_LINES} \\* var\\(--feed-line\\)\\)`));
  assert.match(css, /\.activity-lines \{[^}]*overflow: hidden/);
});
