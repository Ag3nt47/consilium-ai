import assert from "node:assert/strict";
import test from "node:test";
import { planHarnessAssignments } from "../src/harness-assignment.ts";

const pilots = [{ id: "cloud" }, { id: "local", local_power: "off" }];
const builtin = { kind: "builtin", id: "super", name: "SwitchBlade", agent: "" };
const review = { kind: "preset", id: "defensive-review", name: "Defensive Review", agent: "" };
const app = { kind: "app", id: "app:own:editor", name: "Editor", agent: "" };
const custom = { kind: "custom", id: "custom:story", name: "Story", instructions: "Review dialogue.", agent: "" };

test("filling gaps keeps saved order and custom instructions, then adds missing rows in catalog order", () => {
  const existing = { ...app, agent: "cloud" };
  const saved = [custom, existing];
  const catalog = [builtin, app, review, { ...custom, instructions: "Default." }, builtin];
  const before = structuredClone({ saved, catalog, pilots });
  const plan = planHarnessAssignments(saved, catalog, pilots, "local", false);
  assert.deepEqual(plan, {
    next: [{ ...custom, agent: "local" }, existing, { ...builtin, agent: "local" }, { ...review, agent: "local" }],
    added: 2, assigned: 1, replaced: 0,
  });
  assert.deepEqual({ saved, catalog, pilots }, before);
  assert.deepEqual(planHarnessAssignments(plan.next, catalog, pilots, "local", false), {
    next: plan.next, added: 0, assigned: 0, replaced: 0,
  });
});

test("replacement counts only changed assignments and leaves unavailable apps outside the catalog alone", () => {
  const unavailable = { ...app, agent: "local" };
  const same = { ...builtin, agent: "cloud" };
  const saved = [unavailable, same, { ...custom, agent: "local" }, review];
  const plan = planHarnessAssignments(saved, [custom, review, builtin, custom], pilots, "cloud", true);
  assert.deepEqual(plan, {
    next: [unavailable, same, { ...custom, agent: "cloud" }, { ...review, agent: "cloud" }],
    added: 0, assigned: 1, replaced: 1,
  });
  assert.equal(saved[2].agent, "local");
  assert.equal(saved[3].agent, "");
});

test("missing and stale pilot selections cannot add or reassign rows", () => {
  const saved = [{ ...builtin, agent: "cloud" }, custom];
  for (const id of [undefined, "", "  ", "removed"]) {
    assert.deepEqual(planHarnessAssignments(saved, [builtin, custom, app], pilots, id, true), {
      next: saved, added: 0, assigned: 0, replaced: 0,
    });
  }
});

test("stored rows exclude discovery details, task text, provider data and non-custom instructions", () => {
  const saved = [{ ...custom, task: "One-off request" }];
  const catalog = [{ ...app, command: "sample", found: "sample-path" }, { ...review, instructions: "Override" }];
  const { next } = planHarnessAssignments(saved, catalog, [{ id: "cloud", path: "provider" }], "cloud", false);
  assert.deepEqual(next, [custom, { ...app, agent: "cloud" }, { ...review, agent: "cloud" }]);
});
