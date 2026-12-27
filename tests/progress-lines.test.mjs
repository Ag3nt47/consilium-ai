import assert from "node:assert/strict";
import test from "node:test";
import { createLiveProgress, statusText } from "../src/live-progress.mjs";
import { QUIET_MS, followMessages, parseDuration, parseProgressLine, progressFromMessages } from "../src/progress-lines.mjs";

const MIN = 60_000;
const says = (text, ts, sender = "claude") => ({ sender, kind: "message", text, ts });

function setup() {
  const clock = { at: 10_000_000 };
  const store = createLiveProgress({ now: () => clock.at });
  return { clock, store, follow: followMessages(store, { now: () => clock.at }) };
}

test("a line gives a name, percentage, time left and note in any order", () => {
  assert.deepEqual(parseProgressLine("PROGRESS: Windows installer | about 10 min left | 72% | linking"),
    { title: "Windows installer", percent: 72, leftMs: 10 * MIN, state: "running", detail: "linking" });
  assert.equal(parseProgressLine("PROGRESS: Build | done").state, "success");
  assert.equal(parseProgressLine("PROGRESS: Build | 100%").state, "success");
  assert.equal(parseProgressLine("PROGRESS: Build | failed").state, "failed");
  for (const line of ["PROGRESS:", "PROGRESS: <name> | 10%", "Our PROGRESS: Build | 10%"]) assert.equal(parseProgressLine(line), null);
});

test("lengths of time", () => {
  assert.deepEqual(["10m", "1h 30m", "90 seconds", "1:30", "1:05:00", "soon", "10 mice", ""].map(parseDuration),
    [10 * MIN, 90 * MIN, 90_000, 90_000, 65 * MIN, null, null, null]);
});

test("fenced examples and notes from the app are not reports", () => {
  const events = [
    says("````text\n```\nPROGRESS: Example | 10%\n```\nPROGRESS: Example | 20%\n````", 1),
    { ...says("PROGRESS: Note | 10%", 2), kind: "system" },
  ];
  assert.deepEqual(progressFromMessages(events), []);
});

test("a stated time counts down, and passing it is not called finished", () => {
  const { clock, store, follow } = setup();
  follow.update([says("PROGRESS: Build | 72% | 10 min left", clock.at)], () => "Claude");
  const item = store.getSnapshot()[0];
  assert.equal(item.detail, "Claude");
  assert.equal(statusText(item, clock.at + 4 * MIN), "72% · about 6 min left");
  assert.equal(statusText(item, clock.at + 12 * MIN), "72% · taking longer than usual · running for 12 min");
});

test("a first percentage gives no time, a second gives the pace", () => {
  const { clock, store, follow } = setup();
  const events = [says("PROGRESS: Build | 50%", clock.at)];
  follow.update(events);
  assert.equal(statusText(store.getSnapshot()[0], clock.at + MIN), "50%");
  clock.at += 10 * MIN;
  follow.update([...events, says("PROGRESS: Build | 75%", clock.at)]);
  assert.equal(statusText(store.getSnapshot()[0], clock.at), "75% · about 10 min left");
});

test("a name with only a time is a timer", () => {
  const { clock, store, follow } = setup();
  follow.update([says("PROGRESS: Break | 10 min", clock.at, "human")]);
  assert.equal(statusText(store.getSnapshot()[0], clock.at + 5 * MIN), "50% · 5 min left");
  assert.equal(statusText(store.getSnapshot()[0], clock.at + 11 * MIN), "Time is up");
});

test("done ends the item, and the same name can run again", () => {
  const { clock, store, follow } = setup();
  const events = [says("PROGRESS: Build | 40%", clock.at)];
  follow.update(events);
  clock.at += 5 * MIN;
  events.push(says("PROGRESS: build | done", clock.at));
  follow.update(events);
  assert.equal(statusText(store.getSnapshot()[0], clock.at), "Finished in 5 min");
  events.push(says("PROGRESS: Build | 5%", clock.at + 1));
  follow.update(events);
  assert.equal(store.getSnapshot().length, 1);
  assert.equal(store.getSnapshot()[0].state, "running");
});

test("opening an old chat shows neither finished nor abandoned reports", () => {
  const { clock, store, follow } = setup();
  follow.update([
    says("PROGRESS: Old | 40%", clock.at - QUIET_MS - 1),
    says("PROGRESS: Over | 40%\nPROGRESS: Over | done", clock.at),
    says("PROGRESS: Long | 60 min left", clock.at - 30 * MIN),
  ]);
  assert.deepEqual(store.getSnapshot().map((item) => item.title), ["Long"]);
});

test("a repeat read changes nothing, so a hidden item stays hidden", () => {
  const { clock, store, follow } = setup();
  const events = [says("PROGRESS: Build | 40%", clock.at)];
  follow.update(events);
  const before = store.getSnapshot();
  follow.update([...events, says("unrelated", clock.at)]);
  assert.equal(store.getSnapshot(), before);
});

test("a deleted message or a closed chat takes its items away", () => {
  const { clock, store, follow } = setup();
  store.post({ id: "command:x", title: "Other work" });
  const events = [says("PROGRESS: A | 40%", clock.at), says("PROGRESS: B | 40%", clock.at)];
  follow.update(events);
  follow.update(events.slice(1));
  assert.deepEqual(store.getSnapshot().map((item) => item.title), ["Other work", "B"]);
  follow.stop();
  assert.deepEqual(store.getSnapshot().map((item) => item.title), ["Other work"]);
});
