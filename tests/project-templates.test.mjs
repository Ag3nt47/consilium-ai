import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { conditionsOf } from "../src/mission.mjs";
import { firstAnswers, missionFrom, templateSteps, PROJECT_TEMPLATES } from "../src/project-templates.mjs";

const filled = (template, more = {}) => ({ ...firstAnswers(template), subject: "a lantern that is afraid of the dark", ...more });
/** Every set of choices a template offers. */
const choices = (template) => template.asks.filter((each) => each.choices).reduce((all, each) => all.flatMap((one) => each.choices.map((choice) => ({ ...one, [each.id]: choice }))), [{}]);

test("every template, with every choice, writes a mission that fits the mission's own limits", () => {
  for (const template of PROJECT_TEMPLATES) for (const choice of choices(template)) for (const folder of [true, false]) {
    const long = Object.fromEntries(template.asks.filter((each) => !each.choices).map((each) => [each.id, "w ".repeat(400)]));
    for (const answers of [filled(template, choice), { ...choice, ...long }]) {
      const { goal, conditions } = missionFrom(template, answers, folder);
      assert.ok(goal.length <= 4000, `${template.id}: ${goal.length}`);
      assert.doesNotMatch(goal + conditions, /undefined|null|\[object|  /, template.id);
      const list = conditionsOf(conditions);
      assert.ok(list.length >= 3 && list.length <= 12 && list.every((line) => line.length <= 300), template.id);
      assert.equal(list.length, conditions.split("\n").length, "no condition is dropped");
    }
  }
});

test("the subject is needed, and comes early enough for the reminder every AI gets", () => {
  for (const template of PROJECT_TEMPLATES) {
    assert.equal(missionFrom(template, firstAnswers(template), true), null);
    assert.equal(missionFrom(template, filled(template, { subject: " \n " }), true), null);
    const { goal } = missionFrom(template, filled(template), true);
    assert.ok(goal.indexOf("a lantern that is afraid of the dark") < 120, template.id);
  }
});

test("choices change what is asked for, an unknown one falls back, and files are asked for only with a folder", () => {
  const film = PROJECT_TEMPLATES.find((template) => template.id === "film");
  const drawn = missionFrom(film, filled(film), true), solid = missionFrom(film, filled(film, { look: "3D" }), false);
  assert.match(drawn.goal, /hand-drawn 2D film, 30 seconds long[\s\S]*`anime` card/);
  assert.match(solid.goal, /3D film[\s\S]*`film` card/);
  assert.match(drawn.goal + drawn.conditions, /film\/story\.md/);
  assert.doesNotMatch(solid.goal + solid.conditions, /film\/story\.md/);
  assert.deepEqual(missionFrom(film, filled(film, { look: "stolen" }), true), drawn);
});

test("a template asks for original work and leaves publishing and approvals to the person", () => {
  for (const id of ["film", "game", "model"]) assert.match(missionFrom(PROJECT_TEMPLATES.find((each) => each.id === id), filled(PROJECT_TEMPLATES.find((each) => each.id === id)), true).goal, /Everything is original/);
  const source = readFileSync(new URL("../src/ProjectTemplates.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(source, /api\b|startMission|autoRun/, "it only fills the form in");
});

test("step cards isolate every template step, keep the brief and fit native limits", () => {
  for (const template of PROJECT_TEMPLATES) for (const choice of choices(template)) {
    const answers = Object.fromEntries(template.asks.map(({ id }) => [id, "📎".repeat(200)]));
    const { goal } = missionFrom(template, { ...answers, ...choice }, true);
    const steps = templateSteps(goal);
    assert.equal(steps.length, template.id === "game" ? 7 : 6);
    for (const [i, step] of steps.entries()) {
      assert.ok(step.goal.startsWith(`Work only on step ${i + 1} of ${steps.length}.`));
      assert.ok(step.goal.includes(step.task));
      assert.ok(step.goal.includes(answers.subject));
      assert.ok(step.goal.length <= 4000);
      assert.ok(conditionsOf(step.conditions).every((line) => [...line].length <= 300));
      assert.ok(steps.every((s) => s === step || !step.goal.includes(s.task)));
      if (template.id === "app") assert.match(step.goal, /Publishing it anywhere is the human's decision/);
    }
    assert.deepEqual(templateSteps(goal.replace("2. ", "4. ")), []);
  }
  assert.deepEqual(templateSteps("A request\n\nSteps, in order:\n1. made up"), []);
});
