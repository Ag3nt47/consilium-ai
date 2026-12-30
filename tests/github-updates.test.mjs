import assert from "node:assert/strict";
import test from "node:test";
import { filesOf } from "../src/side-by-side.mjs";
import { decision, skillPatch } from "../src/features/github-updates/review.mjs";

const item = { kind: "skill", id: "skill/example", repo: "owner/example", token: "review-1", previous: 5, state: "review" };

test("approve and skip use the exact reviewed token and never select a backup", () => {
  for (const kind of ["skill", "tool", "module", "project"]) {
    for (const action of ["approve", "skip"]) {
      const answer = decision({ ...item, kind }, action);
      assert.deepEqual(answer, { id: item.id, token: item.token, action, previous: 0 });
      assert.notDeepEqual(answer, decision({ ...item, kind, token: "review-2" }, action));
      assert.equal(decision({ ...item, kind, token: "" }, action), null);
      assert.equal(decision({ ...item, kind, repo: "" }, action), null);
    }
  }
  assert.equal(decision(item, "always"), null);
});

test("a previous version token never allows installing a waiting or skipped update", () => {
  for (const state of ["unlinked", "current", "waiting", "skipped", "updated", "pending", "error"]) {
    assert.equal(decision({ ...item, state }, "approve"), null);
    assert.equal(decision({ ...item, state }, "skip"), null);
  }
});

test("only linked skills with a saved version can be restored", () => {
  assert.deepEqual(decision({ ...item, state: "updated" }, "restore"),
    { id: item.id, token: item.token, previous: 5, action: "restore" });
  for (const invalid of [{ previous: 0 }, { previous: -1 }, { repo: "" }, { token: "" },
    { kind: "tool" }, { kind: "module" }, { kind: "project" }]) {
    assert.equal(decision({ ...item, ...invalid }, "restore"), null);
  }
});

function compare(before, after) {
  const files = filesOf(skillPatch(before, after));
  assert.equal(files.length, 1);
  const [file] = files;
  const text = (side) => file.rows.flatMap((row) => row[side] ? [row[side].text] : []).join("\n");
  assert.equal(text("left"), before);
  assert.equal(text("right"), after);
  return file;
}

test("review keeps unchanged instructions aligned around multiple edits", () => {
  const file = compare("same\nold\nkept\ntail", "same\nnew\nmore\nkept\nalso new\ntail");
  assert.equal(file.added, 3);
  assert.equal(file.removed, 1);
  assert.ok(file.rows.some((row) => row.left?.text === "kept" && row.right?.text === "kept"));
});

test("skill text cannot supply a second patch or hide a line in a hunk header", () => {
  compare("diff --git a/a b/b\n+++ b/example\n<script>", "@@ -1 +1 @@\n\n+text\n---\n");
  compare("one\n", "one");
  compare("", "new");
  compare("first\r\nsecond", "");
  compare("unchanged", "unchanged");
});

test("review of a large rewrite preserves both complete versions", () => {
  compare("start\n" + "old\n".repeat(2000) + "end", "start\n" + "new\n".repeat(2000) + "end");
});
