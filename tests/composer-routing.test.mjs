import assert from "node:assert/strict";
import test from "node:test";
import { composerRoundCount, composerTargetIds, isFullCouncilSelection } from "../src/composer-routing.mjs";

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

test("automatic quota and power exclusions preserve full Council fallback without restoring recipients", () => {
  const members = ["gpt", "claude", "qwen", "llama", "phi"];
  const selected = ["qwen", "llama"];
  const exhausted = new Set(["gpt", "claude"]);
  const poweredOff = new Set(["phi"]);
  assert.equal(isFullCouncilSelection(members, selected, exhausted, poweredOff), true);
  assert.deepEqual(composerTargetIds(members, selected, true, [...exhausted], [...poweredOff]), selected);
});

test("a manually deselected local AI keeps an otherwise identical send an explicit subset", () => {
  const members = ["gpt", "claude", "qwen", "llama", "deepseek", "phi"];
  const selected = ["qwen", "llama"];
  const exhausted = new Set(["gpt", "claude"]);
  const poweredOff = new Set(["phi"]);
  assert.equal(isFullCouncilSelection(members, selected, exhausted, poweredOff), false);
  assert.deepEqual(composerTargetIds(members, selected, true, [...exhausted], [...poweredOff]), selected);
});
