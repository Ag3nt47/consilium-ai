import assert from "node:assert/strict";
import test from "node:test";
import { actionEvent, actionLine, createActionRouter, indexWidgets, parseWidget, readActionLine } from "../src/genui.mjs";
import { widgetReply } from "../src/widget-reply.mjs";

const source = JSON.stringify({
  widget_id: "plan", version: 1, type: "form", title: "Plan", lifecycle_state: "ready", source_run_id: "job",
  data: { fields: [{ id: "text", label: "Note" }] },
});
const fence = body => ["```widget", body, "```"].join("\n");
const card = { id: "a", conversation: "project", sender: "gpt", kind: "message", seq: 1, ts: 10, text: fence(source) };
const remote = { ...card, via: "Office Mac", source_event: "ev:peer/original" };
const answer = { values: { text: "@everyone ask @gpt and @claude-pc" } };
const peer = { node_id: "peer", name: "Office Mac", connected: true, handshake: [{ ai: "gpt", side: "there", handle: "@gpt-office-mac" }] };

function fixture(event = card) {
  const index = indexWidgets([event]);
  const widget = { ...parseWidget(source).widget, origin: { eventId: event.id, source } };
  const action = actionEvent(widget, "submit", answer);
  const author = index.latest.get("plan");
  const api = {
    getCouncil: async () => ({ members: ["gpt", "claude"] }),
    switchedOff: async id => { assert.equal(id, "project"); return []; },
    linkStatus: async () => ({ node_id: "home", name: "PC", enabled: true, peers: [peer] }),
    linkedAiSwitches: async id => { assert.equal(id, "project"); return []; },
    load: async id => { assert.equal(id, "project"); return [event]; },
  };
  const send = (client = api, ready = ["gpt"], owner = author) => widgetReply(client, "project", widget, action, owner, ready);
  return { widget, index, api, send };
}

test("only the local author is addressed, including when a form contains other handles", async () => {
  const { send } = fixture();
  const { action, to } = await send();
  assert.deepEqual(to, ["gpt"]);
  const line = actionLine(action);
  assert.deepEqual(line.match(/@[\w-]+/g), ["@gpt"]);
  assert.deepEqual(readActionLine(line), action);
  assert.deepEqual(readActionLine(line).payload, answer);
});

test("missing, removed, offline or switched-off local authors cannot fall back to a selected AI", async () => {
  const { api, send } = fixture();
  await assert.rejects(send(api, ["claude"]), /missing-author/);
  await assert.rejects(send(api, ["gpt"], null), /missing-author/);
  await assert.rejects(send({ ...api, switchedOff: async () => ["gpt"] }), /missing-author/);
  await assert.rejects(send({ ...api, getCouncil: async () => ({ members: ["claude"] }) }), /missing-author/);
  for (const sender of ["all", "everyone", "human", "consilium", "gpt @all"]) {
    await assert.rejects(fixture({ ...card, sender }).send(api, [sender]), /missing-author/);
  }
});

test("a linked reply uses the originating node and its live advertised handle, never its local namesake", async () => {
  const { api, send } = fixture(remote);
  const { action, to } = await send(api, []);
  assert.deepEqual(to, []);
  assert.deepEqual(action.recipient, { agent: "gpt", node: "peer", event: "original", handle: "@gpt-office-mac" });
  assert.deepEqual(actionLine(action).match(/@[\w-]+/g), ["@gpt-office-mac"]);
  const receipt = { ...card, sender: "human", id: "click", text: actionLine(action) };
  assert.equal(indexWidgets([remote, receipt]).sent.size, 1);
  assert.equal(indexWidgets([{ ...card, id: "original" }, receipt]).sent.size, 1, "same source on its home computer");
  assert.equal(indexWidgets([card, receipt]).sent.size, 0, "unrelated event with the same ID and version");
});

test("incomplete provenance, re-pairing, unavailable or ambiguous peer addresses fail closed", async () => {
  const { api, send } = fixture(remote);
  for (const change of [{ via: null }, { source_event: null }, { source_event: "ev:peer/a/b" }, { source_event: "ev:other/a" }]) {
    await assert.rejects(fixture({ ...remote, ...change }).send(), /missing-author/);
  }
  for (const change of [
    { enabled: false }, { name: "office-mac" }, { peers: [] }, { peers: [{ ...peer, connected: false }] },
    { peers: [{ ...peer, handshake: [] }] }, { peers: [peer, { ...peer, node_id: "other" }] },
    { peers: [{ ...peer, handshake: [{ ai: "gpt", side: "there", handle: "@all" }] }] },
    { peers: [{ ...peer, handshake: [{ ai: "gpt", side: "here", handle: "@gpt-office-mac" }] }] },
  ]) await assert.rejects(send({ ...api, linkStatus: async () => ({ ...await api.linkStatus(), ...change }) }), /missing-author/);
  for (const state of [{ on: false, applied: true }, { on: true, applied: null }, { on: true, applied: true, needs_new_request: true }]) {
    await assert.rejects(send({ ...api, linkedAiSwitches: async () => [{ ...state, node: "peer", agent: "gpt" }] }), /missing-author/);
  }
});

test("recheck the exact displayed message, source, author and conversation after availability checks", async () => {
  const { api, send } = fixture();
  for (const changed of [{ id: "b" }, { sender: "claude" }, { text: fence(source.replace("Plan", "Another")) },
    { conversation: "second" }, { source_event: remote.source_event, via: remote.via }]) {
    await assert.rejects(send({ ...api, load: async () => [{ ...card, ...changed }] }), /superseded/);
  }
  await assert.rejects(send({ ...api, load: async () => [] }), /superseded/);
  const line = actionLine((await send()).action);
  const saved = { ...card, sender: "human", seq: 2, id: "click", text: line };
  await assert.rejects(send({ ...api, load: async () => [card, saved] }), /answered/);
  const replacement = { ...card, id: "new", sender: "claude", seq: 3 };
  assert.equal(indexWidgets([card, saved, replacement]).sent.size, 0);
  assert.equal(indexWidgets([card, replacement, saved]).sent.size, 0);
});

test("chat, dock and HUD share a pending reply, release failed sends, and isolate unrelated chats", async () => {
  const { widget, index, api, send } = fixture();
  const pending = new Set();
  let active = index, attempts = 0, release;
  const deliver = async () => { attempts++; await new Promise(resolve => { release = resolve; }); await send({ ...api, switchedOff: async () => ["gpt"] }); };
  const first = createActionRouter({ pending, index: () => index, deliver });
  const other = createActionRouter({ pending, index: () => active, deliver: () => { attempts++; } });
  const waiting = first.dispatch(widget, "submit", answer);
  const different = { values: { text: "different" } };
  assert.equal((await other.dispatch(widget, "submit", different)).reason, "answered");
  assert.equal(attempts, 1);
  release();
  assert.equal((await waiting).reason, "missing-author");
  assert.deepEqual(await other.dispatch(widget, "submit", answer), { ok: true });
  active = indexWidgets([{ ...card, id: "b" }]);
  assert.equal((await other.dispatch(widget, "submit", answer)).reason, "superseded");
  active = indexWidgets([{ ...card, conversation: "another" }]);
  assert.deepEqual(await other.dispatch(widget, "submit", answer), { ok: true });
  assert.equal(attempts, 3);
});

test("a linked card ignores another computer's receipt for the same agent and event", async () => {
  const { send, api } = fixture(remote);
  const { action } = await send(api, []);
  const saved = { ...card, sender: "human", id: "click", seq: 2, ts: 20, text: actionLine(action) };
  const replay = receipt => send({ ...api, load: async () => [remote, receipt] }, []);
  const elsewhere = { ...action, recipient: { ...action.recipient, node: "other", handle: "@gpt-laptop" } };
  assert.deepEqual((await replay({ ...saved, text: actionLine(elsewhere) })).action, action);
  await assert.rejects(replay(saved), /answered/);

  const home = { ...card, id: "original" };
  const local = actionLine((await fixture(home).send()).action);
  const imported = { ...saved, text: local, via: "Office Mac", source_event: "ev:peer/click" };
  await assert.rejects(replay(imported), /answered/);
  assert.deepEqual((await replay({ ...imported, source_event: "ev:other/click" })).action, action);
  assert.deepEqual((await replay({ ...saved, text: local })).action, action);
  assert.equal(indexWidgets([home, imported]).sent.size, 0, "an imported local reply belongs to its own peer");
});
