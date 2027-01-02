import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { KINDS, SKILLS, amount, saved, seconds, share, tokensPerCorrect, typedMoney, typedNumber } from "../src/features/measuring/figures.mjs";
import { VOTERS, WHAT, selectedForDecision, voteValue } from "../src/features/routing/votes.mjs";

const rust = (file) => readFileSync(new URL(`../src-tauri/src/${file}`, import.meta.url), "utf8");

test("what nobody reported is never shown as zero", () => {
  assert.equal(amount(null), "Not reported");
  assert.equal(amount(0), "0");
  assert.equal(share(0, 0), "None yet");
  assert.equal(share(2, 6), "2 of 6 (33%)");
  assert.equal(saved(null, 5), "Not known");
  assert.equal(saved(0, 5), "Not known");
});

test("tokens per correct answer includes misses and keeps missing data distinct from zero", () => {
  assert.equal(tokensPerCorrect({ tokens: 390400, right: 36 }), 390400 / 36);
  assert.equal(amount(tokensPerCorrect({ tokens: 213000, right: 34 })), "6,264.706");
  assert.equal(tokensPerCorrect({ tokens: 0, right: 2 }), 0);
  assert.equal(tokensPerCorrect({ tokens: 100, right: 0 }), null);
  for (const tokens of [null, undefined, -1, Infinity, Number.MAX_SAFE_INTEGER + 1]) {
    assert.equal(amount(tokensPerCorrect({ tokens, right: 2 })), "Not reported");
  }
});

test("a saving and a loss are told apart", () => {
  assert.equal(saved(200, 150), "25% less");
  assert.equal(saved(100, 130), "30% more");
  assert.equal(saved(1000, 1001), "The same");
});

test("times are given in the unit a person would use", () => {
  assert.deepEqual([12, 1500, 12_400, 120_000, undefined].map(seconds), ["12 ms", "1.5 s", "12 s", "2 min", "Not known"]);
});

// A limit that is read wrongly lets an AI use a thousand times as much as was meant.
test("a typed limit is read as it was meant or not at all", () => {
  for (const [text, value] of [["1200000", 1_200_000], ["1,200,000", 1_200_000], ["1 200 000", 1_200_000], ["1.200.000", 1_200_000], ["900,000", 900_000], ["", null], [undefined, null]]) assert.equal(typedNumber(text), value, text);
  for (const wrong of ["1e6", "two", "-5", "12 million", "1200k", "2.5", "1,5", "12,00", "1,200.000", "1234,567"]) assert.ok(Number.isNaN(typedNumber(wrong)), wrong);
  for (const [text, value] of [["2.50", 2.5], ["2,5", 2.5], ["15", 15], ["", null]]) assert.equal(typedMoney(text), value, text);
  for (const wrong of ["1,200.50", "-1", "€5", "5."]) assert.ok(Number.isNaN(typedMoney(wrong)), wrong);
});

test("every vote is put into words with its unit", () => {
  assert.equal(voteValue({ voter: "right_answers", value: 0.875 }), "88%");
  assert.equal(voteValue({ voter: "plan_left", value: 41 }), "41% left");
  assert.equal(voteValue({ voter: "cost", value: 5900.4, cost_unit: "tokens" }), "5,900 tokens");
  assert.equal(voteValue({ voter: "cost", value: 0.0123, cost_unit: "money" }), "0.0123 at saved prices");
  assert.equal(voteValue({ voter: "speed", value: 2300 }), "2.3 s");
});

test("the ballot records the cost unit even for a small token count or a large price", () => {
  const cost = (value, cost_unit) => voteValue({ voter: "cost", value, cost_unit });
  assert.equal(cost(12.5, "money"), "12.50 at saved prices");
  assert.equal(cost(7, "tokens"), "7 tokens");
  assert.equal(cost(7, "money"), "7.00 at saved prices");
  assert.equal(cost(0, "tokens"), "0 tokens");
  assert.equal(cost(0, "money"), "0.00 at saved prices");
  assert.equal(cost(0.0000001, "money"), "<0.000001 at saved prices");
});

test("a saved routing decision without a known cost unit never guesses from the value", () => {
  for (const value of [0, 0.00004, 9, 10, 5900.4]) {
    const vote = { voter: "cost", value };
    assert.equal(voteValue(vote), value + " (unit not recorded)");
    assert.equal(voteValue({ ...vote, cost_unit: "unknown" }), value + " (unit not recorded)");
  }
  for (const value of [null, NaN, -1, Infinity]) {
    assert.equal(voteValue({ voter: "cost", value, cost_unit: "tokens" }), "Not reported");
  }
});

const snake = (name) => name.replace(/(?<!^)([A-Z])/g, "_$1").toLowerCase();
const variants = (text, name) => [...text.split(`enum ${name} {`)[1].split("\n}")[0].matchAll(/^\s+([A-Z]\w+),/gm)].map((found) => snake(found[1]));

test("the panels have a word for everything the engine can say", () => {
  assert.deepEqual(Object.keys(SKILLS).sort(), variants(rust("eval_tasks.rs"), "Skill").sort());
  assert.deepEqual(Object.keys(KINDS).sort(), variants(rust("request_kind.rs"), "Kind").sort());
  assert.deepEqual(Object.keys(VOTERS).sort(), variants(rust("ballot.rs"), "Voter").sort());
  const panel = (file) => readFileSync(new URL(`../src/features/${file}`, import.meta.url), "utf8");
  for (const [file, name, from] of [["preflight/PreflightPanel.tsx", "Outcome", "preflight.rs"], ["mentor/MentorPanel.tsx", "Stage", "mentor.rs"], ["evaluation/EvaluationPanel.tsx", "Verdict", "eval_tasks.rs"]]) {
    for (const word of variants(rust(from), name)) assert.match(panel(file), new RegExp(`\\b${word}: \\[`), `${file} has no words for ${word}`);
  }
  const reasons = [...rust("ratings.rs").split("REASONS: [&str; 5] = [")[1].split("]")[0].matchAll(/"(\w+)"/g)].map((found) => found[1]);
  for (const reason of reasons) assert.match(panel("private-ratings/api.ts"), new RegExp(`\\b${reason}: "`));
});

test("every command the panels call is one the engine has", () => {
  const registered = rust("lib.rs");
  for (const folder of ["evaluation", "private-ratings", "routing", "spend-limits", "council-rounds", "mentor", "self-profile", "preflight"]) {
    const api = readFileSync(new URL(`../src/features/${folder}/api.ts`, import.meta.url), "utf8");
    const names = [...api.matchAll(/command<[^;]*?>\("(\w+)"/gs)].map((found) => found[1]);
    assert.ok(names.length, folder);
    for (const name of names) assert.match(registered, new RegExp(`\\n            \\w+::${name},`), `${folder}: ${name}`);
  }
});

test("the comparison marks only a recorded automatic choice for its own conversation", () => {
  const decision = { conversation: "sample", agents: ["gpt"], what: "completion" };
  for (const what of ["completion", "handover"]) {
    assert.ok(WHAT[what]);
    assert.deepEqual(selectedForDecision({ ...decision, what }), ["gpt"]);
  }
  const route = { ...decision, what: "routing", ballot: { decided: true, chosen: ["gpt", "claude"] } };
  assert.deepEqual(selectedForDecision(route), ["gpt", "claude"]);
  assert.deepEqual(selectedForDecision({ ...route, ballot: { decided: false, chosen: ["gpt"] } }), []);
  assert.deepEqual(selectedForDecision({ ...decision, conversation: "" }), []);
  for (const what of ["check", "limit", "preset", "mentor"]) assert.deepEqual(selectedForDecision({ ...decision, what }), []);
});
