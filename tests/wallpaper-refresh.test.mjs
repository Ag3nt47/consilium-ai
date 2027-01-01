import assert from "node:assert/strict";
import test from "node:test";
import { keepWallpaper, watchWallpaper } from "../src/wallpaper-refresh.mjs";

const minute = 60_000;
const start = new Date(2026, 6, 20, 8).getTime();
const midnight = new Date(2026, 6, 21).getTime();
const photo = { data_url: "new", title: "Today" };
const cached = { data_url: "old", fallback: true };

// Advancing a clock and firing its queued timer are separate operations so a
// suspended window can wake up without delivering intermediate ticks.
function fixture(at = start, visible = true) {
  const win = new EventTarget();
  const doc = new EventTarget();
  doc.visibilityState = visible ? "visible" : "hidden";
  const timers = new Map();
  const loads = [];
  const updates = [];
  let shown = null;
  let id = 0;
  win.setTimeout = (check, delay) => {
    assert.ok(delay > 0 && delay <= minute);
    assert.equal(timers.size, 0, "one active timer at most");
    timers.set(++id, { check, due: at + delay });
    return id;
  };
  win.clearTimeout = key => timers.delete(key);
  const load = () => new Promise((resolve, reject) => loads.push({ resolve, reject }));
  const show = next => {
    shown = keepWallpaper(shown, next);
    updates.push(shown);
  };
  const stop = watchWallpaper(load, show, win, doc, () => at);
  return {
    loads, updates, stop, timers,
    set(time) { at = time; },
    signal(type) {
      const target = ["visibilitychange", "resume"].includes(type) ? doc : win;
      target.dispatchEvent(new Event(type));
    },
    visible(value) {
      doc.visibilityState = value ? "visible" : "hidden";
      this.signal("visibilitychange");
    },
    tick() {
      const [[key, { check, due }]] = timers;
      timers.delete(key);
      at = Math.max(at, due);
      void check();
      return at;
    },
    async finish(value = photo) {
      if (value instanceof Error) loads.at(-1).reject(value);
      else loads.at(-1).resolve(value);
      await Promise.resolve();
    },
  };
}

test("local midnight interrupts a recent success, even partway through a minute", async () => {
  const f = fixture(midnight - 375);
  await f.finish();
  assert.equal(f.tick(), midnight);
  assert.equal(f.loads.length, 2);
  await f.finish();
  f.signal("focus");
  assert.equal(f.loads.length, 2);
  f.stop();
});

test("hidden windows wait, then coalesce visibility, focus and resume after sleep", async () => {
  const f = fixture(midnight - minute, false);
  f.signal("focus");
  assert.equal(f.loads.length, 0);
  f.visible(true);
  await f.finish();
  f.visible(false);
  assert.equal(f.timers.size, 0);
  f.set(midnight + 1);
  f.signal("resume");
  assert.equal(f.loads.length, 1);
  f.visible(true);
  for (const type of ["resume", "focus", "pageshow", "online"]) f.signal(type);
  assert.equal(f.loads.length, 2);
  await f.finish();
  f.set(midnight + 31 * minute);
  f.signal("pageshow");
  assert.equal(f.loads.length, 3);
  f.stop();
});

test("a stale request finishing after midnight never replaces the picture or delays today's request", async () => {
  const f = fixture(midnight - minute);
  f.set(midnight + 12);
  f.signal("focus");
  f.signal("resume");
  assert.equal(f.loads.length, 1);
  await f.finish({ data_url: "yesterday" });
  assert.deepEqual(f.updates, []);
  assert.equal(f.loads.length, 2);
  await f.finish();
  assert.deepEqual(f.updates, [photo]);
  f.stop();
});

test("missing images and rejected requests back off, retain the picture and reset after reconnect", async () => {
  const f = fixture();
  await f.finish();
  f.set(start + 30 * minute);
  f.signal("focus");
  await f.finish(null);
  f.signal("focus");
  assert.equal(f.loads.length, 2);
  assert.equal(f.tick(), start + 31 * minute);
  await f.finish(new Error("offline"));
  f.tick();
  assert.equal(f.loads.length, 3);
  assert.equal(f.tick(), start + 33 * minute);
  await f.finish(cached);
  assert.deepEqual(f.updates, [photo, photo, photo, photo]);
  f.signal("online");
  f.signal("online");
  assert.equal(f.loads.length, 5);
  const fresh = { data_url: "replacement" };
  await f.finish(fresh);
  f.signal("online");
  f.tick();
  assert.equal(f.loads.length, 5);
  assert.equal(f.updates.at(-1), fresh);
  f.stop();
});

test("offline startup uses the cache and retries after 1, 2, 4, 8, 16 and at most 30 minutes", async () => {
  const f = fixture();
  for (const wait of [1, 2, 4, 8, 16, 30, 30]) {
    await f.finish(cached);
    assert.equal(f.updates.at(-1), cached);
    const before = f.loads.length;
    for (let n = 1; n < wait; n++) f.tick();
    assert.equal(f.loads.length, before);
    f.tick();
    assert.equal(f.loads.length, before + 1);
  }
  f.stop();
});

test("an overdue timer or a backwards clock corrects the schedule without focus", async () => {
  const f = fixture();
  await f.finish();
  f.set(start + 45 * minute);
  f.tick();
  assert.equal(f.loads.length, 2);
  await f.finish();
  f.set(start);
  f.signal("resume");
  assert.equal(f.loads.length, 3);
  f.stop();
});

test("switching archive days or disabling the feature cancels timers and ignores late responses", async () => {
  const f = fixture();
  f.stop();
  await f.finish();
  assert.deepEqual(f.updates, []);
  const next = fixture();
  await next.finish();
  next.stop();
  for (const old of [f, next]) {
    old.set(midnight + minute);
    old.signal("focus");
    old.visible(true);
    assert.equal(old.timers.size, 0);
    assert.equal(old.loads.length, 1);
  }
});

test("reconnecting while hidden wakes a backed-off wallpaper only when visible", async () => {
  const f = fixture();
  for (const minutes of [1, 2, 4, 8, 16]) {
    await f.finish(cached);
    for (let n = 0; n < minutes; n++) f.tick();
  }
  await f.finish(cached); // The next scheduled retry is 30 minutes away.
  const before = f.loads.length;
  f.visible(false);
  f.signal("online");
  f.signal("resume");
  assert.equal(f.loads.length, before);
  assert.equal(f.timers.size, 0);
  f.visible(true);
  f.signal("focus");
  assert.equal(f.loads.length, before + 1);
  await f.finish();
  assert.equal(f.updates.at(-1), photo);
  f.stop();
});

test("online during a failing request prompts one retry and then respects backoff", async () => {
  const f = fixture();
  await f.finish();
  f.set(start + 30 * minute);
  f.signal("focus");
  f.signal("online");
  f.signal("online");
  assert.equal(f.loads.length, 2);
  await f.finish(new Error("offline"));
  assert.equal(f.loads.length, 3);
  assert.equal(f.updates.at(-1), photo);
  assert.equal(f.timers.size, 0);
  f.signal("online"); // A duplicate during that retry must not start a retry loop.
  await f.finish(cached);
  f.tick();
  assert.equal(f.loads.length, 3);
  f.tick();
  assert.equal(f.loads.length, 4);
  f.stop();
});

test("a pending reconnect cannot refresh a successful image or revive a stopped watcher", async () => {
  const f = fixture();
  f.signal("online");
  await f.finish();
  assert.equal(f.loads.length, 1);
  f.set(start + 30 * minute);
  f.signal("focus");
  await f.finish(cached);
  assert.equal(f.loads.length, 2);
  f.tick();
  f.signal("online");
  f.stop();
  await f.finish(cached);
  assert.equal(f.loads.length, 3);
  assert.equal(f.timers.size, 0);
});

test("a reconnect before midnight cannot consume the new day's reconnect", async () => {
  const f = fixture(midnight - minute);
  await f.finish(cached);
  f.visible(false);
  f.signal("online");
  f.set(midnight + 1);
  f.visible(true);
  assert.equal(f.loads.length, 2);
  f.signal("online");
  await f.finish(cached);
  assert.equal(f.loads.length, 3);
  await f.finish();
  assert.equal(f.updates.at(-1), photo);
  f.stop();
});

test("a hidden offline restore retries only across midnight and keeps the displayed cache", async () => {
  for (const boundary of [start, midnight]) {
    const f = fixture(boundary - 25_000);
    await f.finish(cached);
    f.visible(false);
    f.set(boundary + 3_000);
    f.signal("resume");
    assert.equal(f.loads.length, 1, "no traffic while hidden");
    f.set(boundary + 8_000);
    f.visible(true);
    f.signal("focus");
    if (boundary === start) {
      assert.equal(f.loads.length, 1, "restoring on the same day respects the retry timer");
      assert.equal(f.tick(), boundary - 25_000 + minute);
      assert.equal(f.loads.length, 2);
    } else {
      assert.equal(f.loads.length, 2, "midnight interrupts the one-minute backoff once");
      await f.finish({ data_url: "different", fallback: true });
      assert.deepEqual(f.updates, [cached, cached]);
      assert.equal(f.tick(), boundary + 8_000 + minute);
      assert.equal(f.loads.length, 3, "the new day starts at a one-minute backoff");
    }
    await f.finish(photo);
    assert.equal(f.updates.at(-1), photo);
    f.stop();
  }
});
