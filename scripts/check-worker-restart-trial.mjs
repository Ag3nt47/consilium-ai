// Exercise the worker restart checkpoint contract with a real temporary profile.
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { sameCheckpoint, workerCheckpoint } from "../src/features/workers/recovery.mjs";

const folder = await mkdtemp(join(tmpdir(), "consilium-worker-restart-"));
try {
  const job = {
    id: "synthetic-job", created_at: 1, since: 2, agent: "local-fixture",
    folder: "synthetic-project", conversation: "synthetic-chat", access: "edit",
    status: "paused", note: "Interrupted", beat_at: null,
    steps: [
      { text: "Prepare", result: "done", tries: [{ at: 10, end: "done", warm: false }], counted: 1 },
      { text: "Verify", result: null, tries: [{ at: 20, end: "cut_off", warm: true }], counted: 1 },
    ],
  };
  const checkpoint = join(folder, "worker.json");
  await writeFile(checkpoint, JSON.stringify(job));
  const restored = JSON.parse(await readFile(checkpoint, "utf8"));

  const interrupted = { ...restored, beat_at: 30 };
  assert.equal(workerCheckpoint(interrupted).settling, true);
  assert.equal(sameCheckpoint(interrupted, restored), false, "restart must wait for an active save");

  assert.deepEqual(workerCheckpoint(restored), {
    settling: false, number: 2, counted: 1, mayHaveEdits: true,
  });
  assert.equal(sameCheckpoint(restored, structuredClone(restored)), true);
  assert.equal(sameCheckpoint(restored, { ...restored, folder: "other-project" }), false);
  assert.equal(sameCheckpoint(restored, { ...restored, checkpoint: "new-revision" }), false);

  const finished = structuredClone(restored);
  finished.steps[1].result = "verified";
  assert.equal(workerCheckpoint(finished).number, null);
  console.log("Worker restart checkpoint trial passed: 7 assertions, 1 temporary profile.");
} finally {
  await rm(folder, { recursive: true, force: true });
}
