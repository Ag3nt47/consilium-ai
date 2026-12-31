import assert from "node:assert/strict";
import test from "node:test";
import { cleanupNotices } from "../src/cleanup-notice.mjs";

const now = 1_700_000_000_000;
const opened = now - 10_000;
const status = {
  version: 1, runId: "run-1", state: "finished", reason: "low-disk", drive: "C:",
  startedAt: now - 5000, finishedAt: now - 2000, freeBefore: 430 * 2 ** 20,
  freeAfter: 45.5 * 2 ** 30, reclaimedBytes: 46 * 2 ** 30, removedCount: 7,
};
const notices = (changes = {}, seen = null) => cleanupNotices({ ...status, ...changes }, seen, opened, now);

test("fast cleanup shows both notices with actual free space and independent removed bytes", () => {
  const [started, ended] = notices();
  assert.match(started.title, /Cleanup started/);
  assert.match(started.detail, /C:.*430 MiB/);
  assert.match(ended.detail, /430 MiB before.*45[.,]5 GiB after.*46 GiB removed/);
  assert.deepEqual(notices({}, started.id), [ended]);
  assert.deepEqual(notices({}, ended.id), []);
  assert.deepEqual(notices({ state: "running", finishedAt: null }, ended.id), []);
});

test("a live start is shown once, then only the end even for a zero-byte run", () => {
  const running = { state: "running", finishedAt: null, reason: "post-update" };
  const [start] = notices(running);
  assert.match(start.title, /Post-update cleanup started/);
  assert.deepEqual(notices(running, start.id), []);
  const [end] = notices({ reclaimedBytes: 0, freeBefore: 0, drive: null }, start.id);
  assert.match(end.detail, /Free space.*0 B before.*0 B removed/);
});

test("reopen shows only a recent outcome and never fabricates missing readings", () => {
  const [failure] = notices({ startedAt: opened - 1, freeBefore: null, freeAfter: null, reclaimedBytes: null, state: "failed" });
  assert.match(failure.title, /errors/);
  assert.match(failure.detail, /unavailable before.*unavailable after/);
  assert.doesNotMatch(failure.detail, /removed|0 B/);
  assert.deepEqual(notices({ finishedAt: now - 25 * 3600_000 }), []);
  assert.deepEqual(notices({ state: "running", startedAt: now - 3 * 3600_000 }), []);
  assert.deepEqual(cleanupNotices(null, null, opened, now), []);
});
