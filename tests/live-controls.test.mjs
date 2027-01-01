import test from "node:test";
import assert from "node:assert/strict";
import { policies, turnOff, preserveSettings, keepWatching } from "../src/features/live-monitor/automation.mjs";

test("an unknown chat grant stays unknown independently of global policies", () => {
  assert.deepEqual(policies("one", null, null).map((p) => p.on), [null, null, null]);
  const council = { auto_run_commands: true, auto_continue: false };
  assert.deepEqual(policies("two", { on: false }, council).map((p) => p.on), [false, true, false]);
  assert.deepEqual(policies(null, { on: true }, council).map((p) => p.id), ["commands", "continue"]);
  assert.match(policies("one", { on: true, full_capacity: true }, council)[0].note, /removes.*Full capacity/);
});

test("each live control revokes exactly its own policy", async () => {
  const calls = [];
  const api = {
    setChatAutoRun: (...args) => { calls.push(["chat", ...args]); return { on: false, full_capacity: false }; },
    setAutoContinue: (...args) => calls.push(["continue", ...args]),
    setAutoRunCommands: (...args) => calls.push(["commands", ...args]),
  };
  for (const id of ["chat", "commands", "continue"]) await turnOff(api, id, "one", () => "one");
  assert.deepEqual(calls, [["chat", "one", false], ["commands", false], ["continue", false]]);
  for (const id of ["chat", "commands", "continue"]) await assert.rejects(turnOff(api, id, "one", () => "two"), /original chat/);
  await assert.rejects(turnOff(api, "chat", "", () => ""), /original chat/);
  await assert.rejects(turnOff(api, "other", "one", () => "one"), /Unknown/);
  assert.equal(calls.length, 3);
});

test("a rejected save or a remaining project grant never appears successful", async () => {
  const api = {
    setChatAutoRun: () => ({ on: false, full_capacity: true }),
    setAutoContinue: async () => { throw new Error("Could not save settings"); },
  };
  await assert.rejects(turnOff(api, "chat", "one", () => "one"), /still active/);
  await assert.rejects(turnOff(api, "continue", "one", () => "one"), /Could not save/);
});

test("a late refresh does not undo saved controls or discard other changes", () => {
  const fetched = { auto_continue: true, auto_run_commands: true, members: ["new"] };
  const current = { auto_continue: false, auto_run_commands: false, members: ["old"] };
  assert.equal(preserveSettings(fetched, current, 2, 2), fetched);
  assert.equal(preserveSettings(fetched, null, 1, 2), fetched);
  assert.deepEqual(preserveSettings(fetched, current, 1, 2), { ...current, members: ["new"] });
});

test("turning off automation keeps existing command boxes busy until they finish", () => {
  const snapshot = { conversation: "one", keys: new Set(["id#0"]) };
  assert.equal(keepWatching(false, 0, snapshot, "one"), true);
  assert.equal(keepWatching(false, 0, snapshot, "two"), false);
  snapshot.keys.clear();
  assert.equal(keepWatching(false, 0, snapshot, "one"), false);
  assert.equal(keepWatching(false, 1, null, "one"), true);
  assert.equal(keepWatching(true, 0, null, "one"), true);
});
