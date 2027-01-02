import assert from "node:assert/strict";
import test from "node:test";
import { latencies } from "../src/features/workers/latency.mjs";
import { sameCheckpoint, workerCheckpoint, workerSelection } from "../src/features/workers/recovery.mjs";

const attempt = (at, end, warm = false) => ({ at, end, warm, first_ms: at, took_ms: at * 2 });
function job() {
  return {
    id: "job", created_at: 1, since: 4, agent: "worker", folder: "project", conversation: "mine",
    access: "edit", status: "paused", note: "Paused", beat_at: null,
    steps: [
      { text: "Check", result: "", tries: [attempt(10, "done")], counted: 1 },
      { text: "Write", result: null, tries: [attempt(20, "cut_off")], counted: 1 },
    ],
  };
}

test("resume waits while an interrupted worker is saving, then follows its actual checkpoint", () => {
  const snapshot = job();
  const active = { ...snapshot, beat_at: 0 };
  assert.equal(workerCheckpoint(active).settling, true);
  assert.equal(sameCheckpoint(active, snapshot), false);
  assert.deepEqual(workerCheckpoint(snapshot), { number: 2, counted: 1, mayHaveEdits: true, settling: false });
  assert.equal(workerCheckpoint({ ...snapshot, access: "read" }).mayHaveEdits, false);
  const late = job();
  late.steps[1].result = "Already done";
  assert.equal(workerCheckpoint(late).number, null);
  assert.equal(sameCheckpoint(snapshot, late), false);
  assert.equal(sameCheckpoint(late, structuredClone(late)), true);
  for (const status of ["running", "stopped", "queued", "done"]) {
    assert.equal(workerCheckpoint({ ...snapshot, status }), null);
  }
});

test("a draft survives ordinary refreshes but cannot follow a new question, project or attempt", () => {
  const snapshot = { ...job(), status: "needs_you", note: "Which file?", checkpoint: "revision-a" };
  assert.equal(sameCheckpoint(snapshot, structuredClone(snapshot)), true);
  assert.equal(sameCheckpoint(snapshot, undefined), false);
  for (const change of [
    { folder: "other" }, { agent: "other" }, { conversation: "other" }, { access: "read" },
    { checkpoint: "revision-b" }, { checkpoint: null }, { checkpoint: undefined },
    { since: 10 }, { note: "Which day?" }, { status: "paused" }, { beat_at: 10 },
  ]) {
    assert.equal(sameCheckpoint(snapshot, { ...snapshot, ...change }), false);
  }
  for (const change of [
    { text: "Something else" }, { tries: [attempt(21, "cut_off")] }, { counted: 0 },
    { tries: [attempt(20, "done")] }, { tries: [] },
  ]) {
    const changed = structuredClone(snapshot);
    Object.assign(changed.steps[1], change);
    assert.equal(sameCheckpoint(snapshot, changed), false);
  }
});

test("latency counts only the last answer that saved a result, excluding blocked replies and retries", () => {
  const snapshot = job();
  const blocked = snapshot.steps[1];
  blocked.tries.push(attempt(50, "done"));
  assert.equal(latencies([snapshot])[0].cold, 1);
  blocked.tries.push(attempt(60, "done", true));
  blocked.result = "Finished after clarification";
  assert.deepEqual(latencies([snapshot]), [{
    agent: "worker", cold: 1, warm: 1, coldFirst: 10, warmFirst: 60, coldTook: 20, warmTook: 120,
  }]);
});

test("a restarted edit job resumes only its persisted unfinished step", () => {
  const snapshot = job();
  const restored = structuredClone(snapshot);
  assert.equal(workerCheckpoint(restored).number, 2);
  assert.equal(workerCheckpoint(restored).mayHaveEdits, true);
  assert.equal(sameCheckpoint(snapshot, restored), true);
  assert.equal(sameCheckpoint(snapshot, { ...restored, conversation: "another-chat" }), false);
  restored.steps[1].result = "verified";
  assert.equal(workerCheckpoint(restored).number, null);
});

test("the first readable worker stays selected when the Council order changes", () => {
  const first = { id: "first", may_read: true }, second = { id: "second", may_read: true };
  const loading = workerSelection(undefined, null);
  assert.equal(loading.selected, null);
  const initial = workerSelection([{ id: "chat", may_read: false }, first, second], loading.selected);
  assert.equal(initial.worker, first);
  assert.equal(initial.selected, first.id);
  const renamed = { ...first, name: "New label" };
  assert.equal(workerSelection([second, renamed], initial.selected).worker, renamed);
  assert.equal(workerSelection([first, second], second.id).worker, second);
});

test("losing a chosen worker or read access leaves the draft waiting for a new choice", () => {
  const first = { id: "first", may_read: true }, second = { id: "second", may_read: true };
  for (const roster of [[], [second], [{ ...first, may_read: false }, second]]) {
    const missing = workerSelection(roster, first.id);
    assert.equal(missing.worker, undefined);
    assert.equal(missing.selected, "");
    assert.equal(workerSelection([first, second], missing.selected).worker, undefined);
  }
  const empty = workerSelection([], null);
  assert.equal(empty.selected, "");
  assert.equal(workerSelection([second], empty.selected).worker, undefined);
});
