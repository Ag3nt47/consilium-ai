// The roadmap's gates rest on evidence that exists, and a closed one cannot be talked open.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { hasTest, judge, stages } from "../scripts/deployment-gates.mjs";

const gates = JSON.parse(readFileSync(new URL("../docs/deployment-gates.json", import.meta.url), "utf8"));
const root = fileURLToPath(new URL("../", import.meta.url));

test("every test a gate names is there and runs, and every figure is in its report", () => {
  for (const stage of Object.values(gates)) for (const gate of stage.gates) {
    const { met, why } = judge(gate, root);
    if (gate.tests) assert.ok(met, `${gate.gate}: ${why}`);
    if (gate.measured) assert.match(why, / against /, gate.gate);
  }
});

test("the mesh stays closed while a gate or an earlier stage is", () => {
  const now = stages(gates, root);
  assert.equal(now.get("4").open, false);
  assert.ok(now.get("4").results.some((result) => !result.met));
  const met = { gates: [{ gate: "a", tests: [["tests/deployment-gates.test.mjs", "the mesh stays closed while a gate or an earlier stage is"]] }] };
  const open = stages({ 2: met, 4: { ...met, needs: ["2"] } }, root);
  assert.ok(open.get("2").open && open.get("4").open);
  const held = stages({ 2: { gates: [{ gate: "b", open: "Nobody tried it." }] }, 4: { ...met, needs: ["2"] } }, root);
  assert.deepEqual([held.get("4").open, held.get("4").closed], [false, ["2"]]);
  assert.equal(stages({ 2: met }, root, () => false).get("2").open, false, "a named test that fails");
});

test("a test that is missing, switched off or only a function is no evidence", () => {
  const rust = "    #[test]\n    #[cfg(unix)]\n    fn runs() {}\n    #[test]\n    #[ignore = \"slow\"]\n    fn sleeps() {}\n    fn helper() {}\n    #[tokio::test]\n    async fn waits() {}\n";
  assert.deepEqual(["runs", "sleeps", "helper", "waits", "gone"].map((name) => hasTest(rust, "a.rs", name)), [true, false, false, true, false]);
  assert.equal(hasTest("// test(\"a\"\n", "a.mjs", "a"), false);
  assert.equal(judge({ gate: "x" }, root).met, false);
  assert.equal(judge({ gate: "x", measured: { source: "docs/none.md", value: "2", atLeast: "1", what: "" } }, root).met, false);
});
