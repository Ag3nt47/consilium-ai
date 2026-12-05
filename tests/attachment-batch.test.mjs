import { test } from "node:test";
import assert from "node:assert/strict";
import { attachPathBatch, attachmentFailureMessage } from "../src/attachment-batch.mjs";

test("partial failure preserves successful files in selection order", async () => {
  const attempted = [];
  const result = await attachPathBatch(
    ["/one.txt", "/broken.txt", "/three.txt"],
    async (path) => {
      attempted.push(path);
      if (path === "/broken.txt") throw new Error("unreadable");
      return [{ name: path.slice(1) }];
    },
    () => true,
  );

  assert.deepEqual(attempted, ["/one.txt", "/broken.txt", "/three.txt"]);
  assert.deepEqual(result, {
    stale: false,
    attachments: [{ name: "one.txt" }, { name: "three.txt" }],
    failures: [{ path: "/broken.txt", error: "unreadable" }],
  });
  assert.equal(attachmentFailureMessage(result.failures), "Couldn't attach broken.txt: unreadable");
});

test("a successful batch has no failure message to replace an unrelated error", async () => {
  const result = await attachPathBatch(
    ["/one.txt"],
    async () => [{ name: "one.txt" }],
    () => true,
  );

  assert.deepEqual(result.failures, []);
  assert.equal(attachmentFailureMessage(result.failures), null);
});

test("complete failure attempts every file and reports failures together", async () => {
  const attempted = [];
  const result = await attachPathBatch(
    ["C:\\first.txt", "C:\\second.txt"],
    async (path) => {
      attempted.push(path);
      throw path.endsWith("first.txt") ? "locked" : new Error("too large");
    },
    () => true,
  );

  assert.deepEqual(attempted, ["C:\\first.txt", "C:\\second.txt"]);
  assert.deepEqual(result.attachments, []);
  assert.deepEqual(result.failures, [
    { path: "C:\\first.txt", error: "locked" },
    { path: "C:\\second.txt", error: "too large" },
  ]);
  assert.equal(
    attachmentFailureMessage(result.failures),
    "Couldn't attach 2 files: first.txt: locked; second.txt: too large",
  );
});

test("switching conversations makes in-flight results stale and stops later uploads", async () => {
  let current = "chat-a";
  let finishFirst;
  const first = new Promise((resolve) => { finishFirst = resolve; });
  const attempted = [];
  const pending = attachPathBatch(
    ["one.txt", "two.txt"],
    async (path) => {
      attempted.push(path);
      await first;
      return [{ name: path }];
    },
    () => current === "chat-a",
  );

  current = "chat-b";
  finishFirst();
  const result = await pending;

  assert.equal(result.stale, true);
  assert.deepEqual(attempted, ["one.txt"]);
  assert.deepEqual(result.attachments, [{ name: "one.txt" }]);
});
