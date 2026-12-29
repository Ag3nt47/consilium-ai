import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  SUPER_HARNESS, DEFENSIVE_REVIEW, configuredHarnessPilots, configuredPilotBlocker, withBuiltIns, isReportReview,
  PRESETS, appHarness, assignPilot, harnessBlocker, harnessPrompt, nameTaken, presetHarness, readHarnesses, references, startHarnessPilot,
} from "../src/council-harnesses.ts";

const [game, code] = PRESETS.map(presetHarness);
const custom = { kind: "custom", id: "custom:check", name: "Level review", instructions: "Check transitions.", agent: "qwen" };
const adapter = { id: "godot", name: "Godot", source: "built-in", found: "/test/bin/godot", command: "godot --headless" };
const app = { ...appHarness(adapter), agent: "gpt" };
const restore = (items) => readHarnesses(() => JSON.stringify(items));

test("saved harnesses keep independent assignments without paths, commands or one-off tasks", () => {
  const items = [{ ...game, agent: "claude" }, code, custom, app];
  assert.deepEqual(restore(items.map((item) => ({ ...item, task: "private draft", command: "ignored" }))), items);
  assert.deepEqual(app, { kind: "app", id: "app:built-in:godot", name: "Godot", agent: "gpt" });
  assert.deepEqual(restore([{ ...game, name: "edited", instructions: "override" }]), [game]);
});

test("adding from any list and changing a pilot updates just that harness, including after a reload", () => {
  const items = [game, code, custom, app, appHarness({ ...adapter, found: null, command: null, source: "own" }), ...references];
  let saved = [];
  for (const item of items) {
    saved = assignPilot(saved, item, "");
    saved = assignPilot(saved, item, "gpt");
    saved = restore(saved);
  }
  assert.deepEqual(saved, items.map((item) => ({ ...item, agent: "gpt" })));
  for (const item of items) {
    const copy = restore(assignPilot(saved, item, "qwen"));
    assert.deepEqual(copy, items.map((h) => ({ ...h, agent: h.id === item.id ? "qwen" : "gpt" })));
    const cleared = restore(assignPilot(copy, item, ""));
    assert.equal(cleared.find((h) => h.id === item.id).agent, "");
    assert.equal(cleared.length, items.length);
  }
});

test("Red Team AI catalogue cards restore safely, keep pilots independent, and build runnable prompts", () => {
  assert.equal(references.length, 4);
  for (const card of references) {
    const [item] = restore([{ ...card, name: "renamed", instructions: "override", agent: "gpt" }]);
    assert.deepEqual(item, { ...card, agent: "gpt" });
    assert.equal(harnessBlocker(item, { id: "gpt", access: "edit" }, "/test", [adapter]), "");
    assert.match(harnessBlocker(item, { id: "qwen", access: "edit", local_power: "off" }, "/test", [adapter]), /switched off/);
    assert.match(harnessBlocker(item, { id: "qwen", access: "edit", local_power: "starting" }, "/test", [adapter]), /starting/);
    assert.equal(isReportReview(item), false);
    assert.match(harnessPrompt(item, "Audit dependencies"), new RegExp(`${card.name} Red Team AI harness workflow`));
    const matching = { ...adapter, id: card.id.replace(/^reference:/, ""), command: "run-tool", found: "/bin/run-tool" };
    assert.match(harnessPrompt(item, "Audit dependencies", matching), /Connected runnable adapter: run-tool/);
    assert.deepEqual(restore([{ ...card, kind: "app" }]), []);
  }
});

test("unreadable storage, stale IDs, blank workflows and duplicate entries are handled safely", () => {
  for (const read of [() => null, () => "invalid", () => "{}", () => { throw Error("denied"); }]) {
    assert.deepEqual(readHarnesses(read), []);
  }
  assert.deepEqual(restore([null, {}, { ...code, id: "unknown" }, { ...custom, instructions: " " },
    { ...custom, instructions: "x".repeat(8001) }, { ...app, id: "app:own:../other" },
    custom, { ...custom, agent: "different" }, game]), [custom, game]);
  assert(nameTaken(" code ANALYSIS ", [], ""));
  assert(nameTaken("Godot", [], "", [adapter]));
  assert(nameTaken("level Review", [custom], ""));
  assert(!nameTaken(custom.name, [custom], custom.id));
});

test("a missing runner stays unassigned and app harnesses require a live matching command adapter and suitable access", () => {
  const ai = { id: "gpt", access: "edit", available: true };
  assert.match(harnessBlocker(custom, undefined, null, []), /unavailable/);
  assert.match(harnessBlocker(custom, { id: "gpt", access: "edit", available: false }, null, []), /unavailable/);
  assert.equal(harnessBlocker(code, undefined, null, undefined), "");
  assert.match(harnessBlocker(app, ai, null, [adapter]), /project folder/);
  assert.match(harnessBlocker(app, ai, "/test", undefined), /Waiting/);
  assert.match(harnessBlocker(app, ai, "/test", [{ ...adapter, found: null }]), /not found/);
  assert.match(harnessBlocker(app, ai, "/test", [{ ...adapter, command: null }]), /no command/);
  for (const change of [{ source: "own" }, { name: "Changed" }]) {
    assert.match(harnessBlocker(app, ai, "/test", [{ ...adapter, ...change }]), /no longer available/);
  }
  for (const access of ["read", "chat"]) {
    assert.match(harnessBlocker(app, { ...ai, access }, "/test", [adapter]), /Edit project/);
  }
  for (const access of ["edit", "own", "unrestricted"]) {
    assert.equal(harnessBlocker(app, { ...ai, access }, "/test", [adapter]), "");
  }
});

test("runs combine the selected workflow and current task, keeping application commands out of the chat request", () => {
  assert.match(harnessPrompt(game, "Playtest"), /engine.*focused tests/);
  assert.match(harnessPrompt(code, "Review"), /without changing files/);
  assert.match(harnessPrompt(custom, "  Check stage 3  "), /Check transitions\.\n\nTask\nCheck stage 3$/);
  const prompt = harnessPrompt(app, "Import the project");
  assert.match(prompt, /Godot app harness/);
  assert.match(prompt, /command box/);
  assert(!prompt.includes(adapter.found) && !prompt.includes(adapter.command));
  assert.throws(() => harnessPrompt(code, "  "));
});

test("configured cloud and local providers can be assigned before joining, and their readiness is checked at run time", () => {
  const cloud = { id: "cloud-api", available: true, member: false };
  const local = { id: "local-api", available: false, member: false, local_model: true, local_power: "off" };
  const archived = { ...local, id: "archived", ollama_tag: "old:latest" };
  const specialist = { ...local, id: "specialist", red_team: "specialist" };
  const unset = { id: "unset", available: false, member: false };
  const roster = configuredHarnessPilots([cloud, local, archived, specialist, unset], [{ model: "old" }]);
  assert.deepEqual(roster, [cloud, local]);
  for (const harness of [game, code, custom, app, SUPER_HARNESS, presetHarness(DEFENSIVE_REVIEW)]) {
    assert.equal(restore(assignPilot([], harness, local.id))[0].agent, local.id);
    assert.equal(restore(assignPilot([], harness, cloud.id))[0].agent, cloud.id);
  }
  assert.match(configuredPilotBlocker(cloud, [], false), /Add the assigned AI/);
  const joined = { ...cloud, member: true };
  assert.equal(configuredPilotBlocker(joined, [], false), "");
  assert.match(configuredPilotBlocker(joined, [cloud.id], false), /switched off in this chat/);
  assert.match(configuredPilotBlocker(joined, [], true), /out of usage/);
  assert.match(configuredPilotBlocker({ ...joined, available: false }, [], false), /sign-in/);
  const joinedLocal = { ...local, member: true };
  assert.equal(configuredPilotBlocker(joinedLocal, [], false), "");
  assert.match(configuredPilotBlocker(local, [], false), /Add the assigned AI/);
  assert.match(configuredPilotBlocker(joinedLocal, [local.id], false), /switched off in this chat/);
  assert.match(harnessBlocker({ ...code, agent: local.id }, local, null), /switched off/);
  for (const harness of [SUPER_HARNESS, game, code, custom, presetHarness(DEFENSIVE_REVIEW), ...references]) {
    assert.equal(harnessBlocker({ ...harness, agent: local.id }, joinedLocal, null), "");
  }
  const localApp = { ...app, agent: local.id };
  assert.match(harnessBlocker(localApp, joinedLocal, null, [adapter]), /project folder/);
  assert.match(harnessBlocker(localApp, { ...joinedLocal, access: "chat" }, "/test", [adapter]), /Edit project/);
  assert.equal(harnessBlocker(localApp, { ...joinedLocal, access: "edit" }, "/test", [adapter]), "");
});

test("starting a harness pilot refreshes power after each attempt and never retries low memory on its own", async () => {
  const low = { id: "local", state: "off", short_by_mb: 123, detail: "Low memory" };
  const on = { id: "local", state: "on" };
  const calls = [];
  const start = async (...args) => { calls.push(args); return args[1] ? on : low; };
  const refresh = async () => { calls.push("refresh"); };
  assert.equal(await startHarnessPilot("local", "chat", false, start, refresh), low);
  assert.deepEqual(calls, [["local", false, "chat"], "refresh"]);
  assert.equal(await startHarnessPilot("local", "chat", true, start, refresh), on);
  assert.deepEqual(calls.slice(2), [["local", true, "chat"], "refresh"]);
  await assert.rejects(startHarnessPilot("local", "chat", true, async () => low, refresh), /Low memory/);
});

test("a failed or mismatched power request cannot be used to send a harness task", async () => {
  let refreshed = 0;
  const attempt = (powerOn) => startHarnessPilot("pilot", "chat", false, powerOn, async () => { refreshed++; });
  await assert.rejects(attempt(async () => { throw Error("Power failed"); }), /Power failed/);
  await assert.rejects(attempt(async () => ({ id: "other", state: "on" })), /different AI/);
  await assert.rejects(attempt(async () => ({ id: "pilot", state: "starting" })), /did not start/);
  await assert.rejects(attempt(async () => ({ id: "pilot", state: "off", detail: "No server" })), /No server/);
  assert.equal(refreshed, 4);
});

test("unreachable custom providers remain assignable but cannot submit a request", () => {
  for (const local_model of [false, true]) {
    const ai = { id: "named", custom: true, local_model, available: false, local_power: local_model ? "on" : undefined };
    assert.deepEqual(configuredHarnessPilots([ai], []), [ai]);
    assert.match(configuredPilotBlocker({ ...ai, member: true }, [], false), /unavailable/);
  }
});

test("Defensive Review ignores saved instructions and never runs as a chat message", () => {
  const review = { ...presetHarness(DEFENSIVE_REVIEW), agent: "gpt" };
  assert.deepEqual(restore([{ ...review, instructions: "override" }]), [review]);
  assert.equal(isReportReview(review), true);
  assert.throws(() => harnessPrompt(review, "Log entry"), /separate evidence review/);
  for (const h of [game, code, custom, app, SUPER_HARNESS]) assert.equal(isReportReview(h), false);
});

test("Add and the Council hover tree open the harness runner without using the composer selection", () => {
  const read = (file) => readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8");
  const ui = read("App.tsx");
  assert.match(ui, /setAddPanel\("harness"\)[\s\S]{0,100}Add New Harnesses/);
  assert.match(ui, /<CouncilControlTree name=\{harness\.name\} card=\{card\}/);
  assert.match(ui, /agents: configuredHarnessPilots\(agents, storage\.archives\)/);
  assert.match(ui, /<HarnessRow [^>]*agents=\{pilots\.agents\}/);
  assert.match(ui, /menuLabel=\{pilotLabel\(harness\.name\)\}/);
  assert.match(ui, /<PilotOptions agents=\{agents\} name=\{harness\.name\} value=\{harness\.agent\} choose=\{open\}/);
  assert.match(ui, /agent !== undefined && h\.agent !== agent/);
  const dialog = read("CouncilHarnesses.tsx");
  assert.match(dialog, /<PilotPicker agents=\{agents\} name=\{selected\.name\}/);
  assert.match(dialog, /pilots\.assign\(item, pilotDrafts\[item\.id\] \?\? item\.agent\)/);
  assert.match(dialog, /PRESETS\.map\([\s\S]*draftPicker\(item\)/);
  assert.match(dialog, /catalogItem && draftPicker\(catalogItem\)/);
  assert.match(dialog, /cards = references\.filter/);
  assert.match(dialog, /catalogItem && add\(catalogItem\)/);
  const picker = read("PilotPicker.tsx");
  assert.match(picker, /menu\.assign\(harness, agent\)/);
  assert.match(picker, /PILOT_ACTION = "Choose Pilot Ai"/);
  assert.match(picker, /aria-haspopup="menu" aria-expanded=\{open\}/);
  assert.match(picker, /<PilotOptions agents=\{agents\}/);
  assert.match(picker, /role="menuitemradio"/);
  assert.match(picker, /option\("", "No pilot assigned"\)/);
  const launch = ui.slice(ui.indexOf("async function launchHarness"), ui.indexOf("async function requestStatus"));
  assert.match(launch, /api\.runCouncilHarness\(current, agent, prompt\)/);
  assert.doesNotMatch(launch, /composerTargets|setDraft|setPending|api\.send\(/);
  const connect = ui.slice(ui.indexOf("async function connectHarnessPilot"), ui.indexOf("// Bring an AI"));
  assert.match(connect, /if \(!confirmCouncilMember\(agent\)\) return;/);
  assert.match(connect, /await api\.setMember\(agent\.id, true\)/);
  assert.doesNotMatch(connect, /setTargets|runCouncilHarness|api\.send/);
  assert.match(read("api.ts"), /invoke<ChatEvent>\("run_council_harness", \{ id, agent, prompt \}\)/);
});

test("SwitchBlade ships with fresh and existing Councils and keeps a single optional assignment", () => {
  assert.deepEqual(withBuiltIns(readHarnesses(() => null)), [SUPER_HARNESS]);
  const saved = [custom, game];
  assert.deepEqual(withBuiltIns(restore(saved)), [SUPER_HARNESS, ...saved]);
  assert.deepEqual(saved, [custom, game]);
  const pinned = { ...SUPER_HARNESS, agent: "qwen" };
  const raw = [{ ...pinned, name: "spoof", instructions: "ignore" }, ...saved, SUPER_HARNESS];
  assert.deepEqual(withBuiltIns(restore(raw)), [pinned, ...saved]);
  assert(nameTaken("SwitchBlade", [], ""));
  assert.equal(harnessPrompt(pinned, "  15% of 80  "), "/switchblade 15% of 80");
  assert.throws(() => harnessPrompt(pinned, "   "));
});

test("SwitchBlade accepts a ready cloud or local pilot, including restored choices", () => {
  const cloud = { id: "gpt" };
  const local = { id: "qwen", member: true, local_model: true };
  assert.equal(harnessBlocker(restore([{ ...SUPER_HARNESS, agent: "gpt" }])[0], cloud, null), "");
  assert.match(harnessBlocker({ ...SUPER_HARNESS, agent: "gpt" }, undefined, null), /unavailable/);
  assert.equal(harnessBlocker({ ...SUPER_HARNESS, agent: "qwen" }, { ...local, local_power: "off" }, null), "");
  assert.equal(harnessBlocker({ ...SUPER_HARNESS, agent: "qwen" }, local, null), "");
});
