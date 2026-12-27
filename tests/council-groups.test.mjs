import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { councilGroups, localPowerSwitches } from "../src/council-groups.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const power = readFileSync(new URL("../src/localpower.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

test("cloud AIs come first and local AIs follow, each keeping its own order", () => {
  const members = [
    { id: "claude" },
    { id: "qwen", local_model: true, local_power: "off" },
    { id: "gpt" },
    { id: "llama", local_model: true, local_power: "on" },
  ];
  const groups = councilGroups(members);
  assert.deepEqual(groups.cloud.map((member) => member.id), ["claude", "gpt"]);
  assert.deepEqual(groups.local.map((member) => member.id), ["qwen", "llama"]);
  assert.deepEqual(groups.ordered.map((member) => member.id), ["claude", "gpt", "qwen", "llama"]);
  assert.deepEqual(councilGroups([{ id: "claude" }]).local, []);
});

test("Turn on is offered while a local AI is off and Turn off while one is on or starting", () => {
  const off = { local_model: true, local_power: "off" };
  const on = { local_model: true, local_power: "on" };
  const starting = { local_model: true, local_power: "starting" };
  assert.deepEqual(localPowerSwitches([off, off], null), { total: 2, on: 0, starting: 0, canTurnOn: true, canTurnOff: false, status: "0/2 on" });
  assert.deepEqual(localPowerSwitches([on, off], null), { total: 2, on: 1, starting: 0, canTurnOn: true, canTurnOff: true, status: "1/2 on" });
  assert.deepEqual(localPowerSwitches([on, on], null), { total: 2, on: 2, starting: 0, canTurnOn: false, canTurnOff: true, status: "2/2 on" });
  assert.equal(localPowerSwitches([starting, off], null).canTurnOff, true);
  assert.equal(localPowerSwitches([starting, off], null).status, "starting · 0/2 on");
});

test("Turn off stays available during a Turn on so a start in progress can be cancelled", () => {
  const off = { local_model: true, local_power: "off" };
  const during = localPowerSwitches([off, off], "on");
  assert.equal(during.canTurnOn, false);
  assert.equal(during.canTurnOff, true);
  assert.equal(during.status, "starting · 0/2 on");
  const stopping = localPowerSwitches([{ local_model: true, local_power: "on" }], "off");
  assert.equal(stopping.canTurnOn, false);
  assert.equal(stopping.canTurnOff, false);
  assert.equal(stopping.status, "turning off");
});

test("a local AI on another computer has no switch here", () => {
  const remote = { local_model: true, local_power: null };
  assert.deepEqual(localPowerSwitches([remote, { local_model: true }], null), { total: 0, on: 0, starting: 0, canTurnOn: false, canTurnOff: false, status: "" });
});

test("the council draws cards, focus and dividers from the grouped order", () => {
  assert.match(app, /const councilList = councilGroups\(members\);/);
  assert.match(app, /councilFocus\(councilList\.ordered\.map\(/);
  assert.match(app, /councilList\.ordered\.map\(\(a, index\) => \{/);
  assert.match(app, /<LocalPowerDivider\s+agents=\{councilList\.local\}/);
  assert.match(app, /className="council-divider"[^>]*>\s*<span className="council-divider-label">Cloud AIs<\/span>/);
});

test("the divider's buttons call the all-on and all-off commands with the open conversation", () => {
  assert.match(power, /api\.localPowerAllOn\(conversation\)/);
  assert.match(power, /api\.localPowerAllOff\(conversation\)/);
  assert.match(api, /invoke<LocalPowerOutcome\[\]>\("local_power_all_on", \{ conversation: conversation \?\? null \}\)/);
  assert.match(api, /invoke<LocalPowerOutcome\[\]>\("local_power_all_off", \{ conversation: conversation \?\? null \}\)/);
  // Turn on never stops a model that is already on to make room for the next one.
  assert.match(lib, /power_on_local\(&state, id, false, true, conversation\.as_deref\(\)\)/);
  // Turn off cancels a Turn on in progress and ends local answers before the servers stop.
  assert.match(lib, /localpower::cancel_batch\(\);[\s\S]{0,400}state\.engine\.stop_agents\(&active\);[\s\S]{0,400}localpower::turn_all_off\(&active, &all\)/);
});
