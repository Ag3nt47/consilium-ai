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
  const actions = Object.fromEntries(manifest.actions.map((action) => [action.id, action]));
  const plan = actions["review-plan"].prompt;
  for (const boundary of [
    /standalone harness/,
    /Consilium as an optional client/,
    /screen-and-sound-only/,
    /never reads or changes game files, code, memory, network traffic, or debug hooks/,
    /single-player, anti-cheat-disabled play/,
    /off-by-default input/,
    /focus-loss, stop, and physical-controller takeover/,
    /no model in the survival path/,
    /personal recordings and game assets to stay outside the repository/,
    /leave game files unchanged/,
    /Separate implemented evidence from proposals/,
    /required runtime proof/,
  ]) {
    assert.match(plan, boundary);
  }

  assert.match(actions["grade-practice-run"].prompt, /agent-visible screen and sound/);
  assert.match(actions["grade-practice-run"].prompt, /separate grader uses the range truth/);
  assert.match(actions["grade-practice-run"].prompt, /Do not enable input/);
  assert.match(actions["review-lesson"].prompt, /confirmation in two games/);
  assert.match(actions["review-preflight"].prompt, /input is still off by default/);
  assert.match(actions["review-preflight"].prompt, /Do not recommend enabling input/);

  const text = JSON.stringify(manifest);
  assert.match(manifest.description, /does not launch a game or control input/);
  assert.doesNotMatch(text, /run game|launch game|execute|shell|command/i);
  for (const action of manifest.actions) {
    assert.equal(action.files.required, true);
    assert.equal(action.files.multiple, true);
  }
});
