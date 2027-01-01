import test from "node:test";
import assert from "node:assert/strict";
import { diffProblem, requestReviewedMerge } from "../src/features/evolve/diff-review.mjs";

const diff = { patch: "diff --git a/f b/f\n@@ -1 +1 @@\n-old\n+new", cut: false };

test("a focused review sends only the existing request after checking the same diff again", async () => {
  const calls = [];
  const result = await requestReviewedMerge(diff, async () => { calls.push("read"); return { ...diff }; },
    async (...args) => { calls.push(["request", ...args]); return "card"; });
  assert.equal(result, "card");
  assert.deepEqual(calls, ["read", ["request"]]);
});

test("partial, changed, binary, empty and unreadable diffs cannot request a merge from this view", async () => {
  let asked = false;
  const request = async () => { asked = true; };
  for (const invalid of [
    { ...diff, cut: true }, { ...diff, patch: "" }, { ...diff, patch: diff.patch + "\nBinary files a/bin and b/bin differ" },
  ]) {
    assert.ok(diffProblem(invalid));
    await assert.rejects(requestReviewedMerge(invalid, async () => diff, request));
    await assert.rejects(requestReviewedMerge(diff, async () => invalid, request));
  }
  await assert.rejects(requestReviewedMerge(diff, async () => ({ ...diff, patch: diff.patch + "er" }), request), /changed/);
  await assert.rejects(requestReviewedMerge(diff, async () => { throw new Error("unavailable"); }, request), /unavailable/);
  assert.equal(asked, false);
});
