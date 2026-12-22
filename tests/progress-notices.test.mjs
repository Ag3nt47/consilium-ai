import assert from "node:assert/strict";
import test from "node:test";
import {
  FINISHED_LINGER_MS, STALE_MS, createNoticeBoard, formatLeft, noticeView, noticesFromActivity,
  noticesFromMessages, parseDuration, parseProgressLine, visibleNotices,
} from "../src/progress-notices.mjs";

const MIN = 60_000;
const message = (sender, ts, text) => ({ sender, kind: "message", text, ts });

test("lengths of time are read in the ways people write them", () => {
  assert.equal(parseDuration("10m"), 10 * MIN);
  assert.equal(parseDuration("10 min"), 10 * MIN);
  assert.equal(parseDuration("1h 30m"), 90 * MIN);
  assert.equal(parseDuration("90 seconds"), 90_000);
  assert.equal(parseDuration("1.5 hours"), 90 * MIN);
  assert.equal(parseDuration("1:30"), 90_000);
  assert.equal(parseDuration("1:05:00"), 65 * MIN);
  assert.equal(parseDuration("soon"), null);
  assert.equal(parseDuration("10 monkeys"), null);
  assert.equal(parseDuration(""), null);
});

test("a progress line gives a name, a percentage, a time left and a note in any order", () => {
  assert.deepEqual(parseProgressLine("PROGRESS: Windows installer | 72% | 10 min left | linking"), {
    label: "Windows installer", percent: 72, leftMs: 10 * MIN, state: "running", detail: "linking",
  });
  assert.deepEqual(parseProgressLine("  progress: Tests | about 4m remaining | 31.5%"), {
    label: "Tests", percent: 31.5, leftMs: 4 * MIN, state: "running", detail: "",
  });
  assert.equal(parseProgressLine("PROGRESS: Tea | 3m").leftMs, 3 * MIN);
  assert.equal(parseProgressLine("PROGRESS: Deploy | done").state, "done");
  assert.equal(parseProgressLine("PROGRESS: Deploy | failed | exit code 1").state, "failed");
  assert.equal(parseProgressLine("PROGRESS: Deploy | failed | exit code 1").detail, "exit code 1");
  assert.equal(parseProgressLine("PROGRESS: Deploy | 100%").state, "done");
  assert.equal(parseProgressLine("PROGRESS: Deploy | 250%").percent, 100);
});

test("text that is not a progress line is left alone", () => {
  assert.equal(parseProgressLine("We made good PROGRESS: 72% done"), null);
  assert.equal(parseProgressLine("PROGRESS:"), null);
  assert.equal(parseProgressLine("PROGRESS: | 50%"), null);
  assert.equal(parseProgressLine(`PROGRESS: ${"x".repeat(81)} | 5%`), null);
});

test("later lines with the same name from the same sender update one notice", () => {
  const notices = noticesFromMessages([
    message("claude", 1000, "Starting.\nPROGRESS: Build | 10%"),
    message("gpt", 2000, "PROGRESS: Build | 5%"),
    message("claude", 61_000, "PROGRESS: build | 40% | compiling"),
  ], (id) => id.toUpperCase());
  assert.equal(notices.length, 2);
  const mine = notices.find((n) => n.source === "CLAUDE");
  assert.equal(mine.percent, 40);
  assert.equal(mine.detail, "compiling");
  assert.equal(mine.startedAt, 1000);
  assert.equal(mine.updatedAt, 61_000);
  assert.deepEqual(mine.firstPercent, { percent: 10, at: 1000 });
  assert.equal(notices.at(-1), mine, "the notice updated last is last");
});

test("progress lines inside code blocks, in system notes and in other kinds of event are ignored", () => {
  const notices = noticesFromMessages([
    message("claude", 1, "```\nPROGRESS: Fake | 50%\n```"),
    { sender: "system", kind: "system", text: "PROGRESS: Also fake | 50%", ts: 2 },
    message("claude", 3, "~~~text\nPROGRESS: Fenced | 1%\n~~~\nPROGRESS: Real | 2%"),
  ]);
  assert.deepEqual(notices.map((n) => n.label), ["Real"]);
});

test("a name that finished and is reported again starts a new run", () => {
  const [notice] = noticesFromMessages([
    message("claude", 1000, "PROGRESS: Build | 90%"),
    message("claude", 2000, "PROGRESS: Build | done"),
    message("claude", 9000, "PROGRESS: Build | 5%"),
  ]);
  assert.equal(notice.state, "running");
  assert.equal(notice.startedAt, 9000);
  assert.deepEqual(notice.firstPercent, { percent: 5, at: 9000 });
});

test("a stated time left counts down by the clock and a new percentage replaces an old estimate", () => {
  const [stated] = noticesFromMessages([message("claude", 0, "PROGRESS: Build | 72% | 10 min left")]);
  assert.deepEqual(noticeView(stated, 4 * MIN), { percent: 72, leftMs: 6 * MIN, overdue: false });
  assert.deepEqual(noticeView(stated, 11 * MIN), { percent: 72, leftMs: 0, overdue: true });

  const [replaced] = noticesFromMessages([
    message("claude", 0, "PROGRESS: Build | 72% | 10 min left"),
    message("claude", 2 * MIN, "PROGRESS: Build | 80%"),
  ]);
  assert.equal(replaced.endsAt, null, "an estimate given with an older percentage is not kept");
});

test("with no time given, the time left comes from how fast the percentage has moved", () => {
  const [notice] = noticesFromMessages([
    message("claude", 0, "PROGRESS: Build | 20%"),
    message("claude", 10 * MIN, "PROGRESS: Build | 60%"),
  ]);
  // 40 points in 10 minutes: 40 more points take 10 more minutes.
  assert.deepEqual(noticeView(notice, 10 * MIN), { percent: 60, leftMs: 10 * MIN, overdue: false });
  assert.equal(noticeView(notice, 14 * MIN).leftMs, 6 * MIN);
  assert.deepEqual(noticeView(notice, 25 * MIN), { percent: 60, leftMs: 0, overdue: true });
});

test("no estimate is invented from a single reading or a percentage that went backwards", () => {
  const [once] = noticesFromMessages([message("claude", 0, "PROGRESS: Build | 20%")]);
  assert.deepEqual(noticeView(once, 5 * MIN), { percent: 20, leftMs: null, overdue: false });
  const [back] = noticesFromMessages([
    message("claude", 0, "PROGRESS: Build | 50%"),
    message("claude", MIN, "PROGRESS: Build | 30%"),
  ]);
  assert.equal(noticeView(back, 2 * MIN).leftMs, null);
  const [bare] = noticesFromMessages([message("claude", 0, "PROGRESS: Thinking")]);
  assert.deepEqual(noticeView(bare, MIN), { percent: null, leftMs: null, overdue: false });
});

test("a name with only a time is a timer that fills as the time passes", () => {
  const [timer] = noticesFromMessages([message("human", 0, "PROGRESS: Tea | 4m")]);
  assert.deepEqual(noticeView(timer, MIN), { percent: 25, leftMs: 3 * MIN, overdue: false });
  assert.equal(noticeView(timer, 9 * MIN).percent, 100);
});

test("finished and failed notices show their result", () => {
  const [done] = noticesFromMessages([message("claude", 0, "PROGRESS: Build | 40%"), message("claude", 9, "PROGRESS: Build | done")]);
  assert.deepEqual(noticeView(done, 10), { percent: 100, leftMs: null, overdue: false });
  const [failed] = noticesFromMessages([message("claude", 0, "PROGRESS: Build | 40%"), message("claude", 9, "PROGRESS: Build | failed")]);
  assert.deepEqual(noticeView(failed, 10), { percent: 40, leftMs: null, overdue: false });
});

test("time left is worded for a glance", () => {
  assert.equal(formatLeft(null), "");
  assert.equal(formatLeft(4000), "a few seconds left");
  assert.equal(formatLeft(30_000), "under a minute left");
  assert.equal(formatLeft(10 * MIN), "about 10 min left");
  assert.equal(formatLeft(89 * MIN), "about 89 min left");
  assert.equal(formatLeft(125 * MIN), "about 2 h 5 min left");
  assert.equal(formatLeft(120 * MIN), "about 2 h left");
});

test("an AI working to a plan becomes a notice, and one without a plan does not", () => {
  const notices = noticesFromActivity([
    { conversation: "c1", agent: "claude", label: "Coding", started_at: 100, updated_at: 500, progress: { completed: 3, total: 8, current_task: "Run the tests" } },
    { conversation: "c1", agent: "gpt", label: "Thinking", started_at: 100, updated_at: 500 },
    { conversation: "c1", agent: "gemini", label: "Reading", started_at: 100, updated_at: 500, progress: { completed: 0, total: 0 } },
  ], (id) => id.toUpperCase());
  assert.equal(notices.length, 1);
  assert.equal(notices[0].label, "Run the tests");
  assert.equal(notices[0].source, "CLAUDE");
  assert.equal(notices[0].percent, 38);
  assert.equal(notices[0].detail, "3 of 8 steps");
  assert.equal(notices[0].id, "plan:c1:claude:100", "a new turn is a new notice, so closing one does not hide the next");
});

test("only live notices are drawn: stale ones are dropped and finished ones linger briefly", () => {
  const running = { id: "a", state: "running", updatedAt: 0, endsAt: null };
  const timed = { id: "b", state: "running", updatedAt: 0, endsAt: 60 * MIN };
  const done = { id: "c", state: "done", updatedAt: 0, endsAt: null };
  const ids = (now, dismissed) => visibleNotices([running, timed, done], now, dismissed).map((n) => n.id);
  assert.deepEqual(ids(1000), ["a", "b", "c"]);
  assert.deepEqual(ids(FINISHED_LINGER_MS + 1), ["a", "b"]);
  assert.deepEqual(ids(STALE_MS + 1), ["b"], "a running notice nobody updates is dropped");
  assert.deepEqual(ids(60 * MIN + STALE_MS + 1), [], "a timed one is dropped the same time after it was due");
  assert.deepEqual(ids(1000, new Set(["b"])), ["a", "c"]);
});

test("the board keeps one notice per id and tells subscribers about each change", () => {
  let now = 1000;
  const board = createNoticeBoard(() => now);
  let calls = 0;
  const stop = board.subscribe(() => { calls += 1; });
  const empty = board.snapshot();
  assert.equal(board.snapshot(), empty, "the snapshot is the same array until something changes");

  board.post({ id: "release", label: "Building Consilium", source: "GitHub", percent: 10, leftMs: 20 * MIN });
  now = 5000;
  board.post({ id: "release", label: "Building Consilium", source: "GitHub", percent: 30, leftMs: 15 * MIN });
  const [notice] = board.snapshot();
  assert.equal(board.snapshot().length, 1);
  assert.equal(notice.percent, 30);
  assert.equal(notice.startedAt, 1000);
  assert.equal(notice.updatedAt, 5000);
  assert.equal(notice.endsAt, 5000 + 15 * MIN);
  assert.deepEqual(notice.firstPercent, { percent: 10, at: 1000 });
  assert.equal(calls, 2);

  board.clear("missing");
  assert.equal(calls, 2, "clearing what is not there changes nothing");
  board.clear("release");
  assert.deepEqual(board.snapshot(), []);
  assert.equal(calls, 3);
  stop();
  board.post({ id: "x", label: "X" });
  assert.equal(calls, 3);
  assert.equal(board.snapshot()[0].percent, null);
});
