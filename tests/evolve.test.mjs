// What the panel of a trial-and-measurement run says about it.
import assert from "node:assert/strict";
import test from "node:test";
import { gain, measured, planProblem, trialInputs, runState, tree } from "../src/features/evolve/runs.mjs";

const plan = { goal: "Faster", files: ["a.ts"], measure: "node bench.mjs", reading: "score", better: "lower", rounds: 2, children: 2, agents: ["one"] };

test("a gain is said for the direction that was asked for", () => {
  assert.equal(gain(200, 150, "lower"), "25% better");
  assert.equal(gain(200, 150, "higher"), "25% worse");
  assert.equal(gain(0, 3, "higher"), "3 better", "a start of zero has no percentage");
  assert.equal(gain(5, 5, "lower"), "the same");
});

test("a measurement says how far its samples lay apart, and one that is missing is not a zero", () => {
  assert.equal(measured({ value: 412.63, spread: 9 }, "time"), "412.6 ms (±4.5)");
  assert.equal(measured({ value: 0.1234567, spread: 0 }, "score"), "0.1235");
  assert.equal(measured(null, "score"), "Not measured");
});

test("the tree joins each change to what it came from and marks only a real winner", () => {
  const one = (number, parents, score, made = "changed") => ({ number, parents, made, score: score === null ? null : { value: score, spread: 0 } });
  const candidates = [one(0, [], 10, "start"), one(1, [0], 8), one(2, [0], null), one(3, [1, 2, 9], 7, "combined")];
  const { nodes, edges } = tree({ candidates, best: 3, plan });
  assert.deepEqual(nodes.map((node) => [node.label, node.detail, node.tone]), [["Start", "10", "plain"], ["#1", "8", "plain"], ["#2", "dropped", "off"], ["#3 joined", "7", "good"]]);
  assert.deepEqual(edges.map((edge) => `${edge.from}>${edge.to}`), ["0>1", "0>2", "1>3", "2>3"], "a parent that is not in the list is left out");
  assert.equal(tree({ candidates, best: 0, plan }).nodes[0].tone, "plain", "the start is no win");
});

test("the form says what is missing before the engine is asked", () => {
  assert.equal(planProblem(plan), "");
  assert.match(planProblem({ ...plan, goal: " " }), /what should get better/);
  assert.match(planProblem({ ...plan, files: [] }), /file/);
  assert.match(planProblem({ ...plan, files: ["1", "2", "3", "4", "5"] }), /four/);
  assert.match(planProblem({ ...plan, measure: "a\nb" }), /one line/);
  assert.match(planProblem({ ...plan, agents: [] }), /AI/);
  assert.equal(runState({ state: "something new" }).tone, "plain", "a state that is not known is not called a success");
});

test("trial setup flags editable checks and direct command inputs, including quoted paths", () => {
  assert.deepEqual(trialInputs(["src/sum.ts", "tests/sum.rs", "src/sum.spec.ts", "Cargo.toml"], "npm run bench", []),
    ["tests/sum.rs", "src/sum.spec.ts", "Cargo.toml"]);
  assert.deepEqual(trialInputs(["Tools/time code.py", "validate.mjs"], 'python ".\\tools\\time code.py"', ["node validate.mjs"]),
    ["Tools/time code.py", "validate.mjs"]);
  assert.deepEqual(trialInputs(["src/contest.rs", "sum.js", "src/x[1].ts"], "node checks/assum.jsx", ["tsx src/x[1].ts"]), ["src/x[1].ts"]);
  assert.deepEqual(trialInputs(["bench/resize.mjs", "benches/resize.rs", "src/bencher.rs"], "", []), ["bench/resize.mjs", "benches/resize.rs"]);
  assert.deepEqual(trialInputs(["src/output.rs"], "", []), []);
});
