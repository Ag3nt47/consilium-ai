// The roadmap's gates rest on evidence that exists, and a closed one cannot be talked open.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { hasTest, judge, nodeParserAvailable, runTest, stages } from "../scripts/deployment-gates.mjs";

const gates = JSON.parse(readFileSync(new URL("../docs/deployment-gates.json", import.meta.url), "utf8"));
const root = fileURLToPath(new URL("../", import.meta.url));
const needsParser = nodeParserAvailable() ? {} : { skip: "Node evidence needs typescript-ast. Run npm ci first." };

test("every test a gate names is declared, and every figure is in its report", needsParser, () => {
  for (const stage of Object.values(gates)) for (const gate of stage.gates) {
    const { met, why } = judge(gate, root);
    if (gate.tests) assert.ok(met, `${gate.gate}: ${why}`);
    if (gate.measured) assert.match(why, / against /, gate.gate);
  }
});

test("the mesh stays closed while a gate or an earlier stage is", needsParser, () => {
  const now = stages(gates, root);
  assert.equal(now.get("4").open, false);
  assert.ok(now.get("4").results.some((result) => !result.met));
  const met = { gates: [{ gate: "a", tests: [["tests/text-outline.test.mjs", "one declaration is replaced and everything around it stays as it was"]] }] };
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
  assert.equal(hasTest("// #[test]\nfn helper() {}\n", "a.rs", "helper"), false);
  assert.equal(judge({ gate: "x" }, root).met, false);
  assert.equal(judge({ gate: "x", measured: { source: "docs/none.md", value: "2", atLeast: "1", what: "" } }, root).met, false);
});

test("Rust examples in comments and strings cannot open a stage or its dependents", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium rust gates "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = "safety.rs";
  const gate = { gate: "proof", tests: [[file, "proof"]] };
  const declaration = "#[test]\nfn proof() { assert!(safe()); }";
  for (const example of [
    "/* outer /* nested */\n" + declaration + "\n*/",
    'const SAMPLE: &str = r##"\n' + declaration + '\n"##;',
    'const SAMPLE: &str = "\n' + declaration + '\n";',
  ]) {
    writeFileSync(join(dir, file), example);
    const result = stages({ 2: { gates: [gate] }, 4: { needs: ["2"], gates: [gate] } }, dir);
    assert.equal(result.get("2").open, false, example);
    assert.deepEqual(result.get("4").closed, ["2"]);
    assert.ok(hasTest(example + "\n" + declaration, file, "proof"));
  }
});

test("Rust test attributes survive comments and blank lines without losing ignore", () => {
  const proof = (source) => hasTest(source.replaceAll("\n", "\r\n"), "case.rs", "proof");
  assert.equal(proof('#[ignore = "needs hardware"]\n\n#[test]\nfn proof() {}'), false);
  assert.equal(proof("#[ignore] // later\n/* reason */\n#[test]\nfn proof() {}"), false);
  assert.equal(proof('#[ignore =\n "later"]\n#[test]\nfn proof() {}'), false);
  assert.equal(proof("#[test] #[ignore]\nfn proof() {}"), false);
  assert.equal(proof('#[doc = "#[test]"]\nfn proof() {}'), false);
  assert.equal(proof("#[test] // #[ignore]\n/* explanation */\n\nfn proof() {}"), true);
  assert.equal(proof('#[tokio::test(flavor = "current_thread")]\n// reason\nasync fn proof() {}'), true);
  assert.equal(proof("#[test]\nfn other() {}\nfn proof() {}"), false);
  assert.equal(proof("#[test]\nfn proof() {}\n/* unclosed"), false);
});

test("disabled and empty stages cannot open or satisfy a dependency", () => {
  const good = gates["2"].gates[0];
  for (const stage of [{}, { gates: [] }, { gates: [{ tests: [] }] }, { disabled: true, gates: [good] },
    { enabled: false, gates: [good] }, { gates: [{ ...good, disabled: true }] }]) {
    const out = stages({ 1: stage, 2: { needs: ["1"], gates: [good] } }, root);
    assert.equal(out.get("1").open, false);
    assert.ok(out.get("1").results.some((result) => !result.met && result.why));
    assert.deepEqual(out.get("2").closed, ["1"]);
    assert.equal(out.get("2").open, false);
  }
  const rust = judge(good, root, () => assert.fail("Rust tests run in CI"));
  assert.match(rust.why, /Rust declaration/);
  assert.doesNotMatch(rust.why, /passed/);
});

test("inventory rejects explicit skips, pending tests and empty declarations", needsParser, () => {
  for (const declaration of [
    'test.skip("proof", check)', 'test.todo("proof", check)',
    'test("proof", { timeout: 100, skip: true }, check)', 'test("proof", {\n todo: "later"\n}, check)',
    'test("proof")', 'test("proof", { timeout: 100 })', 'test("proof", async () => {})',
    'test("proof", () => { /* finish later */ })', 'test("proof", function () { ; })',
    'test("proof", { "skip": true }, check)', 'test("proof", { details: {}, todo: "pending" }, check)',
  ]) assert.equal(hasTest(declaration, "case.mjs", "proof"), false, declaration);
  assert.equal(hasTest('test("proof", { skip: false }, check)', "case.mjs", "proof"), true);
});

test("only one direct Node test declaration can supply a gate or its dependencies", needsParser, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium node gates "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = "safety.test.mjs";
  const gate = { gate: "proof", tests: [[file, "proof"]] };
  const declaration = 'test("proof", () => check());';
  const downstream = { needs: ["2"], gates: [{ gate: "ready", tests: [["ready.test.mjs", "ready"]] }] };
  writeFileSync(join(dir, "ready.test.mjs"), 'test("ready", check);');
  for (const sample of [
    "/*\n" + declaration + "\n*/",
    "const example = `\n" + declaration + "\n`;",
    "function later() {\n" + declaration + "\n}",
    "if (false) {\n" + declaration + "\n}",
    declaration + "\n" + declaration,
    declaration + "\n/* unfinished",
  ]) {
    writeFileSync(join(dir, file), sample);
    const out = stages({ 2: { gates: [gate] }, 4: downstream }, dir);
    assert.equal(out.get("2").open, false, sample);
    assert.equal(out.get("4").open, false);
    assert.deepEqual(out.get("4").closed, ["2"]);
  }
  writeFileSync(join(dir, file), [
    'import test from "node:test";',
    "/*", declaration, "*/",
    '  test("proof", { skip: false }, () => { /* run it */ return true; });',
  ].join("\r\n"));
  assert.equal(judge(gate, dir, runTest).met, true, "the real declaration supplies the runner's line");
  assert.equal(stages({ 2: { gates: [gate] }, 4: downstream }, dir).get("4").open, true);
});

test("a passing file, skipped or pending case, or incomplete child cannot prove a named test", needsParser, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium gates "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = "evidence.test.mjs";
  writeFileSync(join(dir, file), `
import assert from "node:assert/strict";
import test from "node:test";
test("skip at runtime", (t) => t.skip("unavailable"));
test("todo at runtime", (t) => t.todo("pending"));
test("incomplete", async (t) => {
  await t.test("ran", () => assert.ok(true));
  await t.test("not ready", (child) => child.skip("unavailable"));
});
test("pending child", async (t) => {
  await t.test("later", (child) => child.todo("pending"));
});
test("proof [v1].", async (t) => {
  await t.test("first", () => assert.ok(true));
  await t.test("second", () => assert.equal(2 + 2, 4));
});
test("proof v!", () => assert.fail("must not run a partial or regex match"));
`);
  const verify = (name) => judge({ tests: [[file, name]] }, dir, runTest);
  for (const name of ["skip at runtime", "todo at runtime", "incomplete", "pending child", "proof v!"]) {
    const result = verify(name);
    assert.equal(result.met, false, name);
    assert.match(result.why, /did not pass/);
  }
  const proof = verify("proof [v1].");
  assert.ok(proof.met, proof.why);
  assert.match(proof.why, /Node passed/);
  // A top-level call still has to register a real test with the Node runner.
  writeFileSync(join(dir, file), 'function test() { console.log("ok 1 - missing"); }\ntest("missing", () => check());');
  assert.match(verify("missing").why, /did not pass/);
});

test("saved generation rates must match the placement and baseline in one unambiguous table", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium rates "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const source = "benchmark.md";
  const measured = { source, placement: "Split", baseline: "Single", value: "5.24", atLeast: "5.73", what: "generation" };
  const table = [
    "| Placement | Prompt tok/s | Generation tok/s | Generation vs direct |",
    "| --- | ---: | ---: | ---: |",
    "| Single | 11.1 ± 1 | 5.73 ± 0.3 | baseline |",
    "| Split | 12.9 ± 1 | 5.24 ± 0.2 | −8.6% |",
  ].join("\r\n");
  const verify = (report, changed = {}) => {
    writeFileSync(join(dir, source), report);
    return judge({ measured: { ...measured, ...changed } }, dir);
  };
  const slower = verify(table);
  assert.equal(slower.met, false);
  assert.equal(slower.invalid, undefined, "valid evidence of a slower result is different from missing evidence");
  const tie = table.replace("5.24", "5.73").replace("−8.6%", "0.0%");
  assert.equal(verify(tie, { value: "5.73" }).met, true);
  const fast = table.replace("5.24", "6.1").replace("−8.6%", "+6.5%");
  const checkFast = (report) => verify(report, { value: "6.1" });
  assert.equal(checkFast(fast).met, true);
  const fenced = ["```markdown", fast, "```"].join("\n");
  for (const example of [fenced, ["~~~~", "~~~", fast, "~~~~"].join("\n")]) {
    assert.equal(checkFast(example).invalid, true, "a fenced example is not evidence");
    assert.equal(checkFast(`${example}\n\n${fast}`).met, true, "only the real report counts");
  }
  for (const continuation of [
    "Split | 12.9 ± 1 | 3.14 ± 0.2 | −45% |",
    "Single | 11.1 ± 1 | 8.2 ± 0.3 | baseline",
    "\n" + table.replace(/^\| /gm, ""),
  ]) {
    assert.equal(checkFast(`${fast}\n${continuation}`).invalid, true);
  }
  for (const [report, changed] of [
    [table, { value: "5.73", atLeast: "5.24" }],
    [table, { placement: "Single", baseline: "Split", value: "5.73", atLeast: "5.24" }],
    [table, { value: "12.9" }], [table, { atLeast: "0.3" }], [table, { atLeast: "5.7" }],
    [table, { value: "" }], [table, { baseline: "Split", atLeast: "5.24" }],
    [table.replace("5.24", "0"), { value: "0" }],
    [table.replace("Prompt tok/s", "Generation tok/s")],
    [table.replace("baseline", "missing")], [table.replace("Split", "Other")],
    [table + "\n| Split | 12.9 ± 1 | 7 ± 0.2 | +22% |"],
    [table + "\n\n" + table], ["In prose 5.73 and 5.24", { value: "5.73", atLeast: "5.24" }],
  ]) {
    const result = verify(report, changed);
    assert.equal(result.met, false);
    assert.equal(result.invalid, true);
  }
});

test("only a visible measurement table can satisfy a stage and its dependents", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium archived rates "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const measured = { source: "benchmark.md", placement: "Split", baseline: "Direct", value: "6.1", atLeast: "5.73" };
  const table = [
    "| Placement | Generation tok/s | Generation vs direct |",
    "| --- | ---: | ---: |",
    "| Direct | 5.73 ± 0.3 | baseline |",
    "| Split | 6.1 ± 0.2 | +6.5% |",
  ].join("\r\n");
  const verify = (lines, expected) => {
    writeFileSync(join(dir, measured.source), lines.join("\r\n"));
    const result = stages({ 4: { gates: [{ measured }] }, 5: { needs: ["4"], gates: [{ measured }] } }, dir);
    assert.equal(result.get("4").open, expected);
    assert.equal(result.get("5").open, expected);
    assert.deepEqual(result.get("5").closed, expected ? [] : ["4"]);
  };
  verify(["<!-- archived", table, "-->"], false);
  verify(["   <!-- draft", table], false);
  const slower = table.replace("6.1", "5.24").replace("+6.5%", "−8.6%");
  verify(["<!-- archived", slower, "-->", "", table], true);
  verify(["<!-- archived", table, "-->", "", slower], false);
  verify(["<!-- archived", "~~~", table, "-->", "", table], true);
  verify(["~~~", "<!--", "~~~", "", table], true);
  verify(["<!-- note -->", "", table], true);
});

test("generation changes must agree with the measured baseline even when it appears last", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "consilium deltas "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const measured = { source: "benchmark.md", placement: "Split", baseline: "Direct", value: "6.1", atLeast: "5.73" };
  const verify = (change, other = "−8.6%", value = measured.value) => {
    writeFileSync(join(dir, measured.source), [
      "| Placement | Generation tok/s | Generation vs direct |",
      "| --- | ---: | ---: |",
      `| Split | ${value} ± 0.2 | ${change} |`,
      `| Other | 5.24 ± 0.2 | ${other} |`,
      "| Direct | 5.73 ± 0.3 | baseline |",
    ].join("\n"));
    return judge({ measured: { ...measured, value } }, dir);
  };
  assert.equal(verify("6.5%", "-8.6%").met, true);
  for (const change of ["−8.6%", "−6.5%", "6.4%", "6.5", "", "unknown", "6.5% extra"]) {
    const result = verify(change);
    assert.equal(result.met, false, change);
    assert.equal(result.invalid, true, change);
  }
  assert.equal(verify("+6.5%", "+8.6%").invalid, true, "another row contradicts the baseline");
  const nearTie = verify("0.0%", "−8.6%", "5.7299");
  assert.equal(nearTie.invalid, undefined);
  assert.equal(nearTie.met, false, "a rounded zero change cannot turn a slower rate into a tie");
});
