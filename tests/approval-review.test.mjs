import test from "node:test";
import assert from "node:assert/strict";
import { commandIsCurrent, toolIsCurrent, jobIsCurrent, patchIsComplete, verifyMerge } from "../src/approval-review.mjs";

const command = { kind: "command", event: "one", index: 1, sender: "council", ts: 42, text: "git status", label: "sh", risk: null, linked: false };
const inbox = (...items) => ({ groups: [{ conversation: "a", items }] });
const job = { id: "job", project: "site", title: "Improve search", state: "ready", base: "abc", commit: "def", ended: 8,
  checks: "passed", review: { by: "other", passed: true, said: "Looks good." } };
const view = (...jobs) => ({ jobs });
const changes = { cut: false, patch: "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b" };

test("command review follows its exact local box across inbox reordering", () => {
  assert.ok(commandIsCurrent(inbox({ ...command, index: 0 }, command), "a", command));
  for (const changed of [{ event: "two" }, { index: 2 }, { sender: "someone" }, { ts: 43 }, { text: "git status " },
    { label: "cmd" }, { risk: "updated" }, { linked: true }, { kind: "control" }]) {
    assert.ok(!commandIsCurrent(inbox({ ...command, ...changed }), "a", command));
  }
  assert.ok(!commandIsCurrent(inbox(command), "b", command));
  assert.ok(!commandIsCurrent(inbox(command, command), "a", command));
  assert.ok(!commandIsCurrent(null, "a", command));
  assert.ok(!commandIsCurrent(inbox(), "a", command));
});

test("review never grants another kind of approval or a linked command", () => {
  for (const over of [{ kind: "control" }, { kind: "tool" }, { kind: "request" }, { linked: true }]) {
    const item = { ...command, ...over };
    assert.ok(!commandIsCurrent(inbox(item), "a", item));
  }
});

test("a tool decision requires one unchanged local call, including the server, tool and complete arguments", () => {
  const tool = { ...command, kind: "tool", label: "files / read", text: '{ "path": "a.txt" }' };
  assert.ok(toolIsCurrent(inbox(command, { ...tool, index: 0 }, tool), "a", tool));
  for (const changed of [
    { text: '{ "path": "b.txt" }' }, { label: "files / write" }, { label: "other / read" }, { kind: "command" },
    { sender: "someone" }, { risk: "changed" }, { event: "two" }, { index: 2 }, { ts: 43 }, { linked: true },
  ]) assert.ok(!toolIsCurrent(inbox({ ...tool, ...changed }), "a", tool));
  for (const change of [{ linked: true }, { linked: undefined }, { label: "" }, { text: "" }, { kind: "request" }, { kind: "control" }, { kind: "command" }]) {
    const bad = { ...tool, ...change };
    assert.ok(!toolIsCurrent(inbox(bad), "a", bad));
  }
  assert.ok(!toolIsCurrent(inbox(tool), "b", tool));
  assert.ok(!toolIsCurrent(inbox(tool, tool), "a", tool));
  assert.ok(!toolIsCurrent({ groups: [...inbox(tool).groups, ...inbox(tool).groups] }, "a", tool));
  assert.ok(!toolIsCurrent(inbox(), "a", tool));
  assert.ok(!toolIsCurrent(null, "a", tool));
});

test("diff review is invalid after any change in target, outcome or review", () => {
  assert.ok(jobIsCurrent(view({ ...job, id: "other" }, structuredClone(job)), job));
  for (const changed of [{ state: "merged" }, { id: "other" }, { project: "another" }, { base: "xyz" },
    { commit: "123" }, { checks: "failed" }, { review: { ...job.review, passed: false } }]) {
    assert.ok(!jobIsCurrent(view({ ...job, ...changed }), job));
  }
  assert.ok(!jobIsCurrent(view(), job));
  assert.ok(!jobIsCurrent(view(job, job), job));
});

test("an unavailable, binary, empty or truncated preview cannot authorize a merge", () => {
  for (const preview of [null, { cut: true, patch: changes.patch }, { cut: false, patch: "" },
    { cut: false, patch: "diff --git a/x b/x\nBinary files a/x and b/x differ" },
    { cut: false, patch: "diff --git a/x b/x\nGIT binary patch\n" }]) {
    assert.ok(!patchIsComplete(preview));
  }
});

test("merge rechecks job and full patch before dispatch, failing closed on a read error", async () => {
  const list = async () => view(job);
  const patch = async (id) => { assert.equal(id, job.id); return structuredClone(changes); };
  assert.ok(await verifyMerge(job, changes, list, patch));
  assert.ok(!await verifyMerge(job, changes, list, async () => ({ ...changes, patch: changes.patch + " " })));
  assert.ok(!await verifyMerge(job, changes, list, async () => ({ ...changes, cut: true })));
  assert.ok(!await verifyMerge(job, changes, async () => view(), assert.fail));
  assert.ok(!await verifyMerge({ ...job, state: "set_aside" }, changes, assert.fail, assert.fail));
  await assert.rejects(verifyMerge(job, changes, list, async () => { throw Error("unreadable"); }), /unreadable/);
});
