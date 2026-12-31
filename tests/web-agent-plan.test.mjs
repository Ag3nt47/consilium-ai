import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { STEPS, planOf, rowsOf } from "../src/features/web-agent/plan.mjs";

test("a plan survives the form and back", () => {
  const plan = { steps: [{ size: [390, 844] }, { open: "http://localhost:5173/" }, { fill: "Name", text: "Ada, the first" }, { choose: "Plan", option: "Free" }, { click: "Join", nth: 2 }, { click: "Go" },
    { press: "Enter" }, { wait: "a" }, { expect: "b" }, { expect_gone: "c" }, { expect_address: "/d" }, { expect_response: "/e", status: 201 }, { expect_response: "/f" }, { shot: "g" }], also: ["cdn.example.com", "x.example.com:8443"] };
  assert.deepEqual(JSON.parse(planOf(rowsOf(JSON.stringify(plan)))), plan);
});

test("what is not a plan is not shown as one", () => {
  for (const text of ["", "[]", "{}", '{"steps":[{"run":"x"}]}', '{"steps":[null]}']) assert.equal(rowsOf(text), null, text);
});

test("the form offers exactly the steps the engine reads", () => {
  const rust = readFileSync(new URL("../src-tauri/src/web_agent/plan.rs", import.meta.url), "utf8");
  const written = rust.slice(rust.indexOf("struct Written {"), rust.indexOf("struct WrittenPlan"));
  const engine = [...written.matchAll(/(\w+): Option</g)].map((match) => match[1]).filter((name) => !["text", "option", "nth", "status"].includes(name));
  assert.deepEqual(STEPS.map((step) => step.kind).sort(), engine.sort());
});
