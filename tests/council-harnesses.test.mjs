import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  SUPER_HARNESS, pilotsFor, runInNewLocalChat, withBuiltIns,
  PRESETS, appHarness, assignPilot, harnessBlocker, harnessPrompt, nameTaken, presetHarness, readHarnesses, references,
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

test("Red Team catalogue harnesses accept pilots and build runnable prompts without saved overrides", () => {
  assert.equal(references.length, 4);
  for (const card of references) {
    const [item] = restore([{ ...card, name: "renamed", instructions: "override", agent: "gpt" }]);
    assert.deepEqual(item, { ...card, agent: "gpt" });
    assert.equal(harnessBlocker(item, { id: "gpt", access: "edit" }, "/test", [adapter]), "");
    assert.match(harnessBlocker(item, { id: "qwen", access: "edit", local_power: "off" }, "/test", [adapter]), /switched off/);
    assert.match(harnessBlocker(item, { id: "qwen", access: "edit", local_power: "starting" }, "/test", [adapter]), /starting/);
    const prompt = harnessPrompt(item, "Test");
    assert.match(prompt, new RegExp(`Run the ${card.name} harness\\.`));
    assert.match(prompt, /Red Team AI harness workflow/);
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
  const ai = { id: "gpt", access: "edit" };
  assert.match(harnessBlocker(custom, undefined, null, []), /unavailable/);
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

test("Add and the Council hover tree open the harness runner without using the composer selection", () => {
  const read = (file) => readFileSync(new URL(`../src/${file}`, import.meta.url), "utf8");
  const ui = read("App.tsx");
  assert.match(ui, /setAddPanel\("harness"\)[\s\S]{0,100}Add New Harnesses/);
  assert.match(ui, /<CouncilControlTree name=\{harness\.name\} card=\{card\}/);
  assert.match(ui, /harnessAgents = councilList\.ordered\.filter\(harnessPilotReady\)/);
  assert.match(ui, /<HarnessRow [^>]*agents=\{harnessAgents\}/);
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
  // A run joins the turn at work, so neither the dialog nor the launch waits for an idle chat.
  assert.doesNotMatch(launch, /busy/);
  assert.doesNotMatch(dialog, /Wait for the current turn/);
  assert.match(read("api.ts"), /invoke<ChatEvent>\("run_council_harness", \{ id, agent, prompt \}\)/);
});

test("Run in a new local chat sends only the chosen pilot and explicit harness prompt", async () => {
  const calls = [];
  const service = {
    getCouncil: async () => ({ default_workspace: "/default" }),
    create: async (...args) => { calls.push(["create", ...args]); return { id: "fresh", workspace: null }; },
    switchedOff: async (id) => { calls.push(["off", id]); return ["other"]; },
    runCouncilHarness: async (...args) => { calls.push(["run", ...args]); },
  };
  const prompt = harnessPrompt(SUPER_HARNESS, "17.5% of 360");
  const result = await runInNewLocalChat(service, "mirror", "qwen", prompt, "/default", () => true);
  assert.equal(result, "fresh");
  assert.deepEqual(calls, [["create"], ["off", "fresh"], ["run", "fresh", "qwen", prompt]]);
});

test("a stale origin, unexpected destination or unavailable pilot never redirects a harness", async () => {
  const service = {
    getCouncil: async () => ({ default_workspace: null }),
    create: async () => ({ id: "fresh", workspace: null }),
    switchedOff: async () => [],
    runCouncilHarness: async () => assert.fail("should not run"),
  };
  const start = (options, open = true) =>
    runInNewLocalChat({ ...service, ...options }, "mirror", "qwen", "task", null, () => open);
  await assert.rejects(start({
    getCouncil: async () => ({ default_workspace: "/changed" }),
    create: async () => assert.fail("should not create a chat for a different project"),
  }), /default project changed/);
  for (const chat of [{ id: "mirror" }, { id: "other", mirrored_at: 0 }, { id: "other", workspace: "/unexpected" }]) {
    await assert.rejects(start({ create: async () => chat }), /confirm a new local/);
  }
  await assert.rejects(start({ switchedOff: async () => ["qwen"] }), /switched off/);
  await assert.rejects(start({}, false), /conversation changed/);
  await assert.rejects(start({ runCouncilHarness: async () => { throw Error("pilot unavailable"); } }), /pilot unavailable/);
});

test("a mirrored chat announces the new destination and protects any work in hand", () => {
  const read = (file) => readFileSync(new URL("../src/" + file, import.meta.url), "utf8");
  const app = read("App.tsx");
  const launch = app.slice(app.indexOf("async function launchHarness"), app.indexOf("async function requestStatus"));
  assert.match(app, /newLocalHarnessChat = meta\?\.mirrored_at != null/);
  assert.match(app, /workspace=\{newLocalHarnessChat \? council\?\.default_workspace \?\? null : projectWorkspaceRoot\}/);
  assert.match(launch, /if \(newLocalHarnessChat\)[\s\S]*await runInNewLocalChat\(/);
  assert.match(launch, /currentRef\.current === current && mayInterrupt\(heldWork\.current\(\)\)[\s\S]*?setCurrent\(target\)/);
  assert.doesNotMatch(launch, /setWorkspace|setAiOn|setChatAutoRun|setAccess|api\.attach|api\.load/);
  const dialog = read("CouncilHarnesses.tsx");
  assert.match(dialog, /Run in new local chat/);
  assert.match(dialog, /No messages, files or chat permissions are copied/);
  assert.match(dialog, /await launch\([^;]+;\s*close\(\);\s*\} catch/);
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

test("SwitchBlade accepts only a ready local pilot, including restored choices", () => {
  const cloud = { id: "gpt" };
  const local = { id: "qwen", local_model: true };
  const agents = [cloud, local];
  assert.deepEqual(pilotsFor(SUPER_HARNESS, agents), [local]);
  assert.deepEqual(pilotsFor(game, agents), agents);
  assert.match(harnessBlocker({ ...SUPER_HARNESS, agent: "gpt" }, cloud, null), /local AI/);
  assert.match(harnessBlocker(SUPER_HARNESS, undefined, null), /local AI/);
  assert.equal(harnessBlocker({ ...SUPER_HARNESS, agent: "qwen" }, local, null), "");
});
