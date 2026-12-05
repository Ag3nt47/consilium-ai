import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const manifest = JSON.parse(readFileSync(new URL("../examples/modules/athena/module.json", import.meta.url), "utf8"));

test("Athena example is review-only and preserves the harness safety boundary", () => {
  assert.equal(manifest.id, "athena");
  assert.deepEqual(manifest.actions.map((action) => action.id), [
    "review-plan",
    "grade-practice-run",
    "review-lesson",
    "review-preflight",
  ]);
  const text = JSON.stringify(manifest);
  assert.match(text, /screen-and-sound-only/);
  assert.match(text, /off by default/);
  assert.match(text, /Do not enable input/);
  assert.doesNotMatch(text, /run game|launch game|execute|shell|command/i);
  for (const action of manifest.actions) {
    assert.equal(action.files.required, true);
    assert.equal(action.files.multiple, true);
  }
});
