import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  actionFromAurelia, deliverChoice, indexScenes, readSceneActionLine, sceneReply, wireStoryline,
} from "../src/scene.mjs";

const spawn = (window = "choices", label = "Ask @everyone and @claude", version) => ({
  type: "SCENE_SPAWN", storyline_id: "travel", windows: [{
    id: window, title: "Trip", component: "action_deck", version,
    payload: { actions: [{ id: "go", label }] },
  }],
});
const fence = data => ["```scene", JSON.stringify(data), "```"].join("\n");
const first = { id: "event1", seq: 1, ts: 10, kind: "message", conversation: "original", sender: "gpt", text: fence(spawn()) };
const other = { ...first, id: "event2", seq: 2, ts: 20, sender: "claude", text: fence(spawn("other")) };
const remote = { ...first, via: "Office Mac", source_event: "ev:node-b/remote1" };
const wire = { type: "USER_ACTION", storyline_id: wireStoryline("original", "travel"), source_window: "choices", action_id: "go" };
const choice = (events, frame = wire) => actionFromAurelia(frame, "original", indexScenes(events));
const peer = { node_id: "node-b", name: "Office Mac", connected: true, handshake: [{ ai: "gpt", side: "there", handle: "@gpt-office-mac" }] };
const api = events => ({
  load: async conversation => { assert.equal(conversation, "original"); return events; },
  switchedOff: async conversation => { assert.equal(conversation, "original"); return []; },
  getCouncil: async () => ({ members: ["gpt", "claude"] }),
  linkStatus: async () => ({ name: "Home", node_id: "node-a", enabled: true, peers: [peer] }),
  linkedAiSwitches: async () => [],
});
const route = (client, action, ready = ["gpt", "claude"]) => sceneReply(client, "original", action, ready);

test("a new author on the same storyline cannot inherit another deck's choices", async () => {
  const events = [first, other];
  const picked = choice(events);
  assert.equal(picked.author, "gpt");
  const { line, to } = await route(api(events), picked);
  assert.deepEqual(to, ["gpt"]);
  assert.deepEqual(line.match(/@[\w-]+/g), ["@gpt"]);
  assert.equal(readSceneActionLine(line).label, "Ask @everyone and @claude");
  const second = choice(events, { ...wire, source_window: "other" });
  assert.deepEqual((await route(api(events), second)).to, ["claude"]);
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const hook = app.slice(app.indexOf("useAureliaScenes(events,"), app.indexOf("const playbackSpectrum ="));
  assert.match(hook, /await sceneReply\(/);
  assert.match(hook, /if \(!stillOpen\(\)\)/);
  assert.doesNotMatch(hook, /composerTargets/);
});

test("an unavailable AI leaves an unsent choice and can be retried after recovery", async () => {
  const picked = choice([first]), client = api([first]), status = { chosen: "", unsent: "" };
  for (const request of [
    () => route(client, picked, ["claude"]),
    () => route({ ...client, getCouncil: async () => ({ members: ["claude"] }) }, picked),
    () => route({ ...client, switchedOff: async () => ["gpt"] }, picked),
  ]) {
    assert.equal(await deliverChoice(status, "Go", request), false);
    assert.equal(status.chosen, "");
    assert.match(status.unsent, /was not sent.*unavailable/);
  }
  assert.equal(await deliverChoice(status, "Go", () => route(client, picked)), true);
  assert.deepEqual(status, { chosen: "Go", unsent: "" });
});

test("a remote deck goes only to its authenticated origin or nowhere", async () => {
  const picked = choice([remote]), client = api([remote]);
  const { line, to } = await route(client, picked, []);
  assert.deepEqual(to, []);
  assert.deepEqual(line.match(/@[\w-]+/g), ["@gpt-office-mac"]);
  assert.deepEqual(JSON.parse(line.slice("SCENE-ACTION: ".length)).recipient,
    { agent: "gpt", event: "remote1", node: "node-b", handle: "@gpt-office-mac" });
  for (const peers of [[], [{ ...peer, connected: false }], [{ ...peer, handshake: [] }], [peer, { ...peer, node_id: "duplicate" }]]) {
    await assert.rejects(route({ ...client, linkStatus: async () => ({ ...await client.linkStatus(), peers }) }, picked), /unavailable/);
  }
  for (const from of [{ source_event: null }, { via: null }, { source_event: "ev:wrong/event" }, { via: "", source_event: "" }]) {
    const events = [{ ...remote, ...from }];
    await assert.rejects(route(api(events), choice(events)), /unavailable/);
  }
});

test("the saved deck must still match the shown event, source, identity, conversation and version", async () => {
  const picked = choice([first]);
  for (const changed of [{ id: "different" }, { text: fence(spawn("choices", "Changed")) }, { sender: "claude" },
    { conversation: "different" }, { via: remote.via, source_event: remote.source_event }]) {
    await assert.rejects(route(api([{ ...first, ...changed }]), picked), /changed or closed/);
  }
  await assert.rejects(route(api([]), picked), /changed or closed/);
  const collision = [first, { ...other, text: first.text }];
  await assert.rejects(route(api(collision), choice(collision)), /cannot be verified/);
  const resolved = [first, { ...other, text: fence({ type: "SCENE_RESOLVE", storyline_id: "travel" }) }];
  assert.equal(choice(resolved), null);
  await assert.rejects(route(api(resolved), picked), /changed or closed/);
  const versioned = [{ ...first, text: fence(spawn("choices", "Take", 2)) }];
  assert.equal(choice(versioned, { ...wire, version: 1 }), null);
  assert.equal(choice(versioned), null);
  assert.equal(choice(versioned, { ...wire, version: 2 }).author, "gpt");
});

test("one reply per deck survives reopening and ignores quotes or command output", async () => {
  const picked = choice([first]);
  const { line } = await route(api([first]), picked);
  const answered = text => [first, { ...other, sender: "human", text }];
  for (const body of [line, picked.line]) {
    await assert.rejects(route(api(answered(body)), picked), /already answered/);
  }
  for (const body of ["> " + line, "Ran command:\n" + line, line.replace("event1", "event2")]) {
    assert.deepEqual((await route(api(answered(body)), picked)).to, ["gpt"]);
  }
});

test("reopening a linked deck only counts receipts for its own computer", async () => {
  const picked = choice([remote]);
  const { line } = await route(api([remote]), picked, []);
  const saved = { ...other, sender: "human", text: line };
  const replay = receipt => route(api([remote, receipt]), picked, []);
  const another = { ...saved, text: line.replace("node-b", "node-c").replace("@gpt-office-mac", "@gpt-laptop") };
  assert.equal((await replay(another)).line, line, "the same AI and event ID on another peer are distinct");
  await assert.rejects(replay(saved), /already answered/);

  // A reply made at the deck's home has a local handle, even after sync.
  const home = { ...first, id: "remote1" };
  const local = await route(api([home]), choice([home]));
  const imported = { ...saved, via: "Office Mac", source_event: "ev:node-b/click", text: local.line };
  await assert.rejects(replay(imported), /already answered/);
  assert.equal((await replay({ ...imported, source_event: "ev:node-c/click" })).line, line);
  assert.equal((await replay({ ...saved, text: local.line })).line, line);
  await assert.rejects(route(api([home, saved]), choice([home])), /already answered/);
});
