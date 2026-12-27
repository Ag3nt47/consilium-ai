import { test } from "node:test";
import assert from "node:assert/strict";
import { createLiveProgress, describeCommand, duration, estimate, isVisible, statusText, DONE_MS, FAILED_MS } from "../src/live-progress.mjs";

function setup(saved = {}) {
  const clock = { at: 1_000_000 };
  const data = new Map(Object.entries(saved));
  const storage = { getItem: (key) => data.get(key) ?? null, setItem: (key, value) => { data.set(key, value); } };
  const open = () => createLiveProgress({ now: () => clock.at, storage });
  return { clock, data, open, store: open() };
}
const only = (store) => { assert.equal(store.getSnapshot().length, 1); return store.getSnapshot()[0]; };

test("reported progress gives a percentage and the time left", () => {
  const { clock, store } = setup();
  store.post({ id: "build", title: "Build", percent: 0 });
  clock.at += 1_542_857;
  store.post({ id: "build", title: "Build", percent: 72 });
  assert.equal(statusText(only(store), clock.at), "72% · about 10 min left");
});

test("work with no earlier run or reported progress shows elapsed time, never a made-up percentage", () => {
  const { clock, store } = setup();
  store.post({ id: "a", title: "A", historyKey: "a" });
  clock.at += 90_000;
  assert.equal(estimate(only(store), clock.at).percent, null);
  assert.equal(statusText(only(store), clock.at), "Running for 2 min");
  store.post({ id: "b", title: "B", startedAt: null });
  assert.equal(statusText(store.getSnapshot()[1], clock.at), "Running");
});

test("earlier successful runs predict the next one, across a restart", () => {
  const { clock, store, open } = setup();
  for (const ms of [100_000, 200_000, 900_000]) {
    store.post({ id: "x", title: "X", historyKey: "x" });
    clock.at += ms;
    store.finish("x", "success");
  }
  store.post({ id: "x", title: "X", historyKey: "x" });
  clock.at += 5_000;
  store.finish("x", "failed");
  const restarted = open();
  restarted.post({ id: "x", title: "X", historyKey: "x" });
  assert.equal(only(restarted).expectedMs, 200_000, "the median, without the failed run");
  clock.at += 50_000;
  assert.equal(statusText(only(restarted), clock.at), "About 25% · about 3 min left");
  clock.at += 250_000;
  const late = estimate(only(restarted), clock.at);
  assert.equal(late.percent, 95);
  assert.equal(statusText(only(restarted), clock.at), "About 95% · taking longer than usual · running for 5 min");
});

test("an unknown start is not learned from unless the real duration is given", () => {
  const { store } = setup();
  store.post({ id: "x", title: "X", historyKey: "x", startedAt: null });
  store.finish("x", "success");
  store.post({ id: "x", title: "X", historyKey: "x", startedAt: null });
  assert.equal(only(store).expectedMs, null);
  store.finish("x", "success", { elapsedMs: 60_000 });
  store.post({ id: "x", title: "X", historyKey: "x" });
  assert.equal(only(store).expectedMs, 60_000);
});

test("short work never appears, not even when it ends", () => {
  const { clock, store } = setup();
  store.post({ id: "x", title: "X", showAfterMs: 4_000 });
  assert.equal(isVisible(only(store), clock.at), false);
  clock.at += 1_000;
  store.finish("x", "success");
  assert.deepEqual(store.getSnapshot(), []);
});

test("hiding lasts for that run only, through later updates", () => {
  const { clock, store } = setup();
  store.post({ id: "x", title: "X" });
  store.dismiss("x");
  store.post({ id: "x", title: "X", percent: 50 });
  assert.equal(isVisible(only(store), clock.at), false);
  store.finish("x", "success");
  assert.deepEqual(store.getSnapshot(), []);
  store.post({ id: "x", title: "X" });
  assert.equal(isVisible(only(store), clock.at), true);
});

test("finished items leave by themselves, and so do items whose source went quiet", () => {
  const { clock, store } = setup();
  store.post({ id: "ok", title: "Ok" });
  store.post({ id: "bad", title: "Bad" });
  store.post({ id: "quiet", title: "Quiet", staleAfterMs: 30_000 });
  store.finish("ok", "success");
  store.finish("bad", "failed");
  clock.at += DONE_MS + 1;
  store.sweep();
  assert.deepEqual(store.getSnapshot().map((item) => item.id), ["bad", "quiet"]);
  clock.at += FAILED_MS + 30_000;
  store.sweep();
  assert.deepEqual(store.getSnapshot(), []);
});

test("a timer counts down to its end", () => {
  const { clock, store } = setup();
  store.post({ id: "t", title: "Break", endsAt: clock.at + 600_000 });
  clock.at += 150_000;
  assert.equal(statusText(only(store), clock.at), "25% · 8 min left");
});

test("damaged saved history is ignored", () => {
  for (const saved of ["not json", "null", "[1]", '{"x":"y"}', '{"x":[null,-5]}']) {
    const { store } = setup({ "consilium.live-progress.history": saved });
    store.post({ id: "x", title: "X", historyKey: "x" });
    assert.equal(only(store).expectedMs, null);
  }
});

test("a command box is named after the build it runs, not its preparation", () => {
  const script = "$w = 'C:\\build'\n# build it\ncd src-tauri && cargo test --locked --lib\nexit 0";
  assert.deepEqual(describeCommand(script), { title: "cargo test --locked --lib", line: "cargo test --locked --lib", repeats: true });
  assert.equal(describeCommand("ls -la").repeats, false);
  assert.equal(describeCommand("").title, "Command");
  assert.equal(describeCommand(`npm run ${"x".repeat(90)}`).title.length, 64);
});

test("durations read naturally", () => {
  assert.deepEqual([9_400, 60_000, 3_600_000, 5_400_000].map(duration), ["9 s", "1 min", "1 h", "1 h 30 min"]);
});
