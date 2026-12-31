import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { councilGroups, localPowerSwitches, redTeamLocalModels, switchBladeLocalModels } from "../src/council-groups.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const power = readFileSync(new URL("../src/localpower.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

test("SwitchBlade hides duplicate discovery entries and preserves explicit pilot identities", () => {
  const qwen = { id: "qwen", local_model: true, member: true, ollama_tag: "qwen" };
  const alias = { ...qwen, id: "alias", member: false, ollama_tag: "registry.ollama.ai/library/Qwen:latest" };
  const phi = { ...alias, id: "phi", ollama_tag: "phi:mini" };
  const phiAlias = { ...phi, id: "phi-alias" };
  const models = [alias, qwen, phi, phiAlias];
  assert.deepEqual(switchBladeLocalModels(models, []), [qwen, phi]);
  assert.deepEqual(switchBladeLocalModels(models, [], "alias"), [alias, qwen, phi]);
  assert.deepEqual(switchBladeLocalModels(models, [], "phi-alias"), [qwen, phiAlias]);
  assert.deepEqual(switchBladeLocalModels(models, [{ model: "qwen:latest" }], "alias"), [phi]);
});

test("Red Team connects to catalogue harnesses and configured local models even when switched off", () => {
  const section = readFileSync(new URL("../src/RedTeamSection.tsx", import.meta.url), "utf8");
  assert.deepEqual(councilGroups([]).redTeam, []);
  assert.match(app, /harnessAgents = councilList\.ordered\.filter\(harnessPilotReady\)/);
  assert.match(section, /CatalogPilot/);
  assert.match(section, /redTeamLocalModels\(agents, archives\)/);
  assert.doesNotMatch(section, /Reference only|red_team\.json/);

  const members = ["llama3", "Llama", "DeepSeek-R1-8B", "Qwen Coder", "Phi"].map((name) => ({
    id: name.toLowerCase().replace(/[^a-z0-9]/g, ""), name, member: true, local_model: true, local_power: "off", available: false,
  }));
  const cloud = { id: "cloud", member: true, available: true };
  assert.deepEqual(redTeamLocalModels([cloud, ...members]), members);
  assert.deepEqual(redTeamLocalModels([cloud]), []);

  const qwen = { id: "qwen", local_model: true, member: true, local_power: "starting", ollama_tag: "qwen" };
  const alias = { ...qwen, id: "alias", member: false, ollama_tag: "registry.ollama.ai/library/Qwen:latest" };
  const spare = { ...alias, id: "spare", local_power: "off", ollama_tag: "phi:mini" };
  const remote = { id: "remote", member: true, local_model: true, available: false };
  const special = { ...qwen, id: "special", red_team: "private", ollama_tag: "private-tag" };
  assert.deepEqual(redTeamLocalModels([alias, qwen, special, remote, spare], [{ model: "qwen:latest", folder: "/ext", bytes: 1 }]), [remote, spare]);
  assert.deepEqual(redTeamLocalModels([alias, qwen, special, remote, spare]), [qwen, remote, spare]);
});

test("Blue, Red and regular Council membership are exclusive, including archives", () => {
  const blue = "hf.co/joker4747/blueteam-gguf:Q4_K_M";
  const groups = councilGroups([
    { id: "gpt" },
    { id: "general", local_model: true, name: "BlueTeam 1.5B", ollama_tag: "llama3" },
    { id: "blue", local_model: true, ollama_tag: blue, local_power: "on" },
    { id: "red", local_model: true, red_team: "private", ollama_tag: blue },
    { id: "archive", local_model: true, ollama_tag: "blueteam-gguf" },
  ], [{ model: "blueteam-gguf:latest", folder: "/external", bytes: 20 }]);
  assert.deepEqual(groups.ordered.map((a) => a.id), ["gpt", "general"]);
  assert.deepEqual(groups.blueTeam.map((a) => a.id), ["blue"]);
  assert.deepEqual(groups.redTeam.map((a) => a.id), ["red"]);
  assert.equal(groups.archived[0].blue_team, "blueteam-gguf");
  assert.equal(localPowerSwitches(groups.local, null).total, 0);
});

test("archived models keep a card, separate from the live list and ordinary power buttons", () => {
  const members = [
    { id: "cloud" },
    { id: "local", local_model: true, local_power: "off" },
    { id: "special", local_model: true, red_team: "private", local_power: "off" },
    { id: "moved", name: "Coder", local_model: true, ollama_tag: "registry.ollama.ai/library/coder", local_power: "off" },
    { id: "remote", local_model: true, local_power: null },
  ];
  const saved = ["coder:latest", "private-archive", "other:7b"].map((model) => ({ model, red_team: model === "private-archive" ? "private" : undefined, folder: "/external", bytes: 10 }));
  const groups = councilGroups(members, saved);
  assert.deepEqual(groups.ordered.map((m) => m.id), ["cloud", "local", "remote"]);
  assert.deepEqual(groups.redTeam.map((m) => m.id), ["special"]);
  assert.equal(localPowerSwitches(groups.local, null).total, 1);
  assert.deepEqual(groups.archived.map((m) => m.name), ["Coder", "private-archive", "other:7b"]);
  assert.equal(groups.archived[1].red_team, "private");
  assert.equal(councilGroups(members).local.some((m) => m.id === "moved"), true);
});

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
  assert.match(app, /councilGroups\(configuredMembers, storage\.archives\)/);
  assert.match(app, /const members = councilList\.ordered;/);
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
