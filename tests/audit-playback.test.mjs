import assert from "node:assert/strict";
import test from "node:test";
import { capturePlayback, movePlayback, PLAYBACK_LIMIT, stillVisible } from "../src/audit-playback.mjs";

const make = (n) => ({ id: "request-" + n, seq: n, ts: 10000 - n, kind: "request", text: "Request " + n, who: "Agent" });

test("snapshot follows local sequence, preserves request order, and excludes hidden fields and entries", () => {
  const entries = [{ ...make(3), hidden: "full hidden conversation text" }, make(1), { ...make(1), id: "second-request", text: "Second request" }];
  const snapshot = capturePlayback(entries);
  assert.deepEqual(snapshot.rows.map((row) => row.text), ["Request 1", "Second request", "Request 3"]);
  assert.doesNotMatch(JSON.stringify(snapshot), /hidden|Request 2|seq/);
  entries[0].text = "mutated";
  entries.push(make(4));
  assert.equal(stillVisible(snapshot, entries), true);
  assert.equal(snapshot.rows[2].text, "Request 3");
  assert.equal(snapshot.rows.length, 3);
  assert.equal(stillVisible(snapshot, entries.slice(1)), false);
});

test("the latest bounded window clips large fields and never modifies the live log", () => {
  const entries = Array.from({ length: PLAYBACK_LIMIT + 2 }, (_, i) => make(i));
  entries[2].text = "🙂".repeat(2002);
  entries[2].who = "x".repeat(300);
  const copy = structuredClone(entries);
  const snapshot = capturePlayback(entries);
  assert.equal(snapshot.rows.length, PLAYBACK_LIMIT);
  assert.equal(snapshot.total, PLAYBACK_LIMIT + 2);
  assert.equal(snapshot.rows[0].id, "request-2");
  assert.match(snapshot.rows[0].text, /🙂…$/u);
  assert.ok(snapshot.rows[0].text.length <= 2000);
  assert.equal(snapshot.rows[0].who.length, 120);
  assert.deepEqual(entries, copy);
});

test("playback steps predictably, explicit seeks pause, late ticks do nothing and the end stops", () => {
  const start = { playing: false, index: 0 };
  const play = movePlayback(start, "play", 3);
  const next = movePlayback(play, "tick", 3);
  assert.deepEqual(next, { playing: true, index: 1 });
  const paused = movePlayback(next, "pause", 3);
  assert.deepEqual(movePlayback(paused, "tick", 3), { playing: false, index: 1 });
  assert.deepEqual(movePlayback(next, "tick", 3), { playing: false, index: 2 });
  assert.deepEqual(movePlayback(next, 99, 3), { playing: false, index: 2 });
  assert.deepEqual(movePlayback(next, -1, 3), start);
  assert.deepEqual(movePlayback(next, "reset", 3), start);
  assert.deepEqual(movePlayback(start, "play", 1), start);
  assert.deepEqual(movePlayback(start, "play", 0), start);
});
