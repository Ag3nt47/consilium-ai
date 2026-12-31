import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { heading, reportText, theoremMark, verdict } from "../src/features/proofs/proofs.mjs";

const rust = readFileSync(new URL("../src-tauri/src/proofs.rs", import.meta.url), "utf8");
const report = { verdict: "proved", language: "lean", checker: "Lean 4.20.0", at_ms: 1, took_ms: 5, notes: [], theorems: [{ name: "a", says: "a : True", assumes: [], verdict: "proved" }] };

test("every verdict of the engine has words of its own, and only a whole proof is called proved", () => {
  const names = rust.match(/pub enum Verdict \{([\s\S]*?)\n\}/)[1].replace(/\/\/\/.*/g, "").match(/\w+/g).map((name) => name.toLowerCase());
  assert.equal(names.length, 8);
  const said = names.map((name) => verdict({ ...report, verdict: name }));
  assert.equal(new Set(said.map((one) => one.text)).size, 8);
  assert.deepEqual(said.filter((one) => one.tone === "good").map((one) => one.badge), ["Proved"]);
  assert.deepEqual(Object.keys(theoremMark).sort(), ["assumes", "gap", "proved", "unclear"]);
});

test("the message holds what each theorem says, what it takes for granted, and the checker's notes", () => {
  const text = reportText({ ...report, verdict: "assumes", theorems: [{ name: "a", says: "a : 1 = 2", assumes: ["ax : False"], verdict: "assumes" }], notes: [{ line: 3, error: false, text: "unused\n variable" }] });
  assert.match(text, /^I had the proof checked by Lean 4\.20\.0: Proved with assumptions\./);
  assert.match(text, /- a : 1 = 2: With assumptions \(ax : False\)\n/);
  assert.match(text, /- Line 3, note: unused variable\n/);
});

test("a proof is listed by its theorem, not by its imports", () => {
  assert.equal(heading("import Mathlib\n\n@[simp] theorem a : True := trivial"), "@[simp] theorem a : True := trivial");
  assert.equal(heading("From Coq Require Import Lia.\nDefinition x := 1."), "Definition x := 1.");
  assert.equal(heading(""), "");
});

test("a proof is checked by its ticket, once, after a yes in the system's own dialog, and the AIs are told not to claim a check", () => {
  assert.match(rust, /fn redeem\(ticket: &str\)[^{]*\{\n\s+with\(&PREPARED, \|all\| all\.remove\(ticket\)\)/);
  const command = rust.slice(rust.indexOf("pub async fn proofs_run("), rust.indexOf("pub async fn proofs_stop("));
  const [redeem, ask, run] = ["redeem(&ticket)?", "confirm_pages(", "run(&engine.data"].map((part) => command.indexOf(part));
  assert.ok(redeem > 0 && redeem < ask && ask < run);
  assert.match(rust, /never say a proof was checked unless the human gives you the result/);
});
