import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { councilGroups, localPowerSwitches, redTeamCards, redTeamCard, redTeamCatalogue } from "../src/council-groups.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const power = readFileSync(new URL("../src/localpower.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

test("Red Team AI starts with four numbered stars and has exactly eleven other cards", () => {
  assert.deepEqual(redTeamCards.map((card) => card.name), [
    "Artex", "Strix", "Decepticon", "Pent-AGI",
    "DeepHat V2 (WhiteRabbitNeo)", "DeepHat-V1-7B", "BugTraceAI-CORE-Apex (26B)",
    "BugTraceAI-CORE-Ultra (27B)", "CYBER-FROST-3.8 (Blackfrost-AI)", "CyberPal 2.0 (20B)",
    "Cyber-Prime 1.1 (2.6B)", "Huihui-Qwen3.5-27B-abliterated", "Huihui-Qwen3.5-27B-abliterated-CT-W4A16",
    "gemma-4-26B-A4B-it-uncensored", "gemma-4-26B-A4B-it-ultra-uncensored-heretic",
  ]);
  assert.deepEqual(redTeamCards.filter((card) => card.priority).map((card) => card.priority), [1, 2, 3, 4]);
  const harnesses = redTeamCards.filter((card) => card.kind === "harness");
  assert.deepEqual(harnesses, redTeamCards.slice(0, 4));
  assert.ok(harnesses.every((card) => !card.source && !card.sizeGiB));
  const displayNames = redTeamCards.filter((card) => card.source).map((card) => card.shortName ?? card.name);
  assert.ok(displayNames.every((name) => name.length <= 24));
  assert.equal(new Set(displayNames.map((name) => name.toLowerCase().replace(/[^a-z0-9]/g, ""))).size, displayNames.length);
  assert.equal(new Set(redTeamCards.map((card) => card.id)).size, 15);
  assert.deepEqual(councilGroups([]).redTeam, []);
  for (const card of redTeamCards) {
    assert.equal(redTeamCard(`owner/${card.id}:latest`), card);
    assert.equal(redTeamCard(`owner/${card.id}:q4`), card);
    assert.equal(redTeamCard(card.name), card);
    if (card.shortName) assert.equal(redTeamCard(card.shortName), card);
    assert.equal(redTeamCard(`${card.id}-extra`), undefined);
  }
});

test("every catalogue harness and configured or local Red Team model works without reference-only blocks", () => {
  const section = readFileSync(new URL("../src/RedTeamSection.tsx", import.meta.url), "utf8");
  const picker = readFileSync(new URL("../src/PilotPicker.tsx", import.meta.url), "utf8");
  assert.match(app, /harnessAgents = \[\.\.\.councilList\.ordered, \.\.\.councilList\.redTeam\]\.filter\(harnessPilotReady\)/);
  assert.match(section, /Harness · Ready/);
  assert.match(section, /references\.map\([\s\S]*<CatalogPilot menu=\{pilots\} harness=\{card\}/);
  assert.doesNotMatch(section, /Reference only/);
  assert.doesNotMatch(section, /redTeamCard\(item\.model\)\?\.source/);
  assert.match(section, /configuredMatch/);
  assert.doesNotMatch(section, /runCouncilHarness/);
  assert.match(picker, /No AIs available/);
  assert.match(picker, /<PilotPicker [^>]*name=\{harness\.name\}/);
});

test("the Red Team catalogue keeps all five local AIs visible even when none can answer", () => {
  const members = ["llama3", "Llama", "DeepSeek-R1-8B", "Qwen Coder", "Phi"].map((name) => ({
    id: name.toLowerCase().replace(/[^a-z0-9]/g, ""), name, member: true, local_model: true, local_power: "off", available: false,
  }));
  const cloud = { id: "cloud", member: true, available: true };
  const { locals, models } = redTeamCatalogue([cloud, ...members]);
  assert.deepEqual(locals, members);
  assert.equal(models.length, 11);
  assert.ok(models.every(({ card, member }) => card.kind !== "harness" && !member));
  assert.deepEqual(redTeamCatalogue([cloud]).locals, []);
});

test("catalogue members take priority over aliases and archived tags stay in recovery", () => {
  const member = { id: "qwen", local_model: true, member: true, local_power: "starting", ollama_tag: "qwen" };
  const alias = { ...member, id: "alias", member: false, ollama_tag: "registry.ollama.ai/library/Qwen:latest" };
  const spare = { ...alias, id: "spare", local_power: "off", ollama_tag: "phi:mini" };
  const remote = { id: "remote", member: true, local_model: true, available: false };
  const special = { ...member, id: "special", red_team: "deephat-v2", ollama_tag: "deephat-v2" };
  const other = { ...special, id: "other", member: false };
  const archive = { model: "qwen:latest" };
  const agents = [alias, other, member, special, remote, spare];
  const { locals, models } = redTeamCatalogue(agents);
  assert.deepEqual(locals, [member, remote, spare]);
  const match = models.find(({ card }) => card.id === special.red_team);
  assert.equal(match.member, special);
  assert.equal(match.configuredMatch, undefined);
  assert.equal(redTeamCatalogue([other]).models.find(({ card }) => card.id === other.red_team).configuredMatch, other);
  assert.deepEqual(redTeamCatalogue(agents, [archive]).locals, [remote, spare]);
});

test("archived models keep a card, separate from the live list and ordinary power buttons", () => {
  const members = [
    { id: "cloud" },
    { id: "local", local_model: true, local_power: "off" },
    { id: "special", local_model: true, red_team: "cyberpal2.0-20b", local_power: "off" },
    { id: "moved", name: "Coder", local_model: true, ollama_tag: "registry.ollama.ai/library/coder", local_power: "off" },
    { id: "remote", local_model: true, local_power: null },
  ];
  const saved = ["coder:latest", "cyber-prime-1.1-2.6b", "other:7b"].map((model) => ({ model, folder: "/external", bytes: 10 }));
  const groups = councilGroups(members, saved);
  assert.deepEqual(groups.ordered.map((m) => m.id), ["cloud", "local", "remote"]);
  assert.deepEqual(groups.redTeam.map((m) => m.id), ["special"]);
  assert.equal(localPowerSwitches(groups.local, null).total, 1);
  assert.deepEqual(groups.archived.map((m) => m.name), ["Coder", "cyber-prime-1.1-2.6b", "other:7b"]);
  assert.equal(groups.archived[1].red_team, "cyber-prime-1.1-2.6b");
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
  assert.match(app, /const councilList = councilGroups\(members, storage\.archives\);/);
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
