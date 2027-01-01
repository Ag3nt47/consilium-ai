import assert from "node:assert/strict";
import test from "node:test";
import { availableSkills, currentChoices, skillChange } from "../src/features/ai-onboarding/skill-choice.mjs";

const old = { id: "run-tests" };
const tool = { id: "tool-format", origin: "wrapper", instance: "original" };
const retired = { id: "old-build", retired: true };
const damaged = { id: "bad-checksum", problem: "changed outside" };
const skills = [old, tool, retired, damaged];

test("automatic skill choices exclude retired and damaged entries and keep wrapper identity", () => {
  assert.deepEqual(availableSkills(skills), [old, tool]);
  assert.deepEqual(skillChange("claude", true, skills), {
    agent: "claude", act: "skills", skills: { "run-tests": "", "tool-format": "original" },
  });
});

test("selecting no skills differs from resetting to every active skill", () => {
  assert.deepEqual(skillChange("gpt", true, []), { agent: "gpt", act: "skills", skills: {} });
  assert.deepEqual(skillChange("gpt", false, [old]), { agent: "gpt", act: "reset-skills" });
});

test("edits retain a choice, recreating a deleted skill does not", () => {
  const saved = skillChange("claude", true, skills).skills;
  const updated = { ...tool, version: 7 };
  assert.deepEqual(currentChoices([old, updated], saved), [old, updated]);
  assert.deepEqual(currentChoices([{ ...old, instance: "recreated" }, { ...tool, instance: "new" }], saved), []);
  assert.deepEqual(currentChoices([{ ...tool, retired: true }, { ...old, problem: "missing" }], saved), []);
  assert.deepEqual(currentChoices(skills, null), []);
});
