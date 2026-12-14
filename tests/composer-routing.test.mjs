import assert from "node:assert/strict";
import test from "node:test";
import { composerRoundCount, composerTargetIds } from "../src/composer-routing.mjs";

test("compact mode ignores stale hidden targets and skips exhausted members", () => {
  assert.deepEqual(
    composerTargetIds(["gpt", "claude", "gemini"], ["gpt"], false, ["gemini"]),
    ["gpt", "claude"],
  );
});

test("advanced mode honors only visible council selections", () => {
  assert.deepEqual(
    composerTargetIds(["gpt", "claude"], ["gpt", "gemini", "claude"], true, ["claude"]),
    ["gpt", "claude"],
    "an exhausted AI may still be explicitly re-enabled while its chip is visible",
  );
});

test("a switched-off local model is never a composer target", () => {
  assert.deepEqual(
    composerTargetIds(["gpt", "qwen"], ["gpt", "qwen"], true, [], ["qwen"]),
    ["gpt"],
    "a stale selected chip cannot route a prompt to an offline local model",
  );
  assert.deepEqual(
    composerTargetIds(["gpt", "qwen"], [], false, [], ["qwen"]),
    ["gpt"],
    "compact routing also excludes offline local models",
  );
});

test("compact mode always sends one round", () => {
  assert.equal(composerRoundCount(false, true, 5), 1);
  assert.equal(composerRoundCount(true, true, 5), 5);
  assert.equal(composerRoundCount(true, false, 5), 1);
});
