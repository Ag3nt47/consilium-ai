import assert from "node:assert/strict";
import test from "node:test";
import { SCENE_BUS_URL, createSceneLink } from "../src/aurelia-link.mjs";
import { createCardHud } from "../src/card-hud.mjs";
import { parseWidget } from "../src/genui.mjs";

/** Timers the test turns by hand, and a socket that records what it is sent. */
function bench({ bus = { url: SCENE_BUS_URL, token: "t0ken" }, onMessage } = {}) {
  const due = [];
  const timers = {
    setTimeout: (run, ms) => { const entry = { run, ms }; due.push(entry); return entry; },
    clearTimeout: (entry) => { const at = due.indexOf(entry); if (at >= 0) due.splice(at, 1); },
  };
  const sockets = [];
  const changes = [];
  const frames = [];
  const state = { bus, reads: 0 };
  const link = createSceneLink({
    readBus: async () => { state.reads += 1; return state.bus; },
    openSocket: (url) => {
      const socket = { url, sent: [], closed: false, send(text) { this.sent.push(JSON.parse(text)); }, close() { if (!this.closed) { this.closed = true; this.onclose?.(); } } };
      sockets.push(socket);
      return socket;
    },
    onChange: (status) => changes.push(`${status.state}${status.hud ? "+hud" : ""}`),
    onMessage: (frame) => { frames.push(frame); onMessage?.(frame); },
    timers,
  });
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  const fire = async (ms) => { const entry = due.find((item) => item.ms === ms); assert.ok(entry, `no ${ms} ms timer among ${due.map((item) => item.ms)}`); timers.clearTimeout(entry); entry.run(); await settle(); };
  const say = (socket, frame) => socket.onmessage({ data: JSON.stringify(frame) });
  return { link, sockets, changes, frames, state, due, settle, fire, say };
}

test("it greets Aurelia with the token and then passes messages both ways", async () => {
  const { link, sockets, changes, frames, settle, say } = bench();
  assert.equal(link.send({ type: "SYNC_FOCUS" }), false, "nothing is sent before the greeting");
  link.start();
  link.start();
  await settle();
  assert.equal(sockets.length, 1);
  assert.equal(sockets[0].url, "ws://127.0.0.1:8765");
  sockets[0].onopen();
  assert.deepEqual(sockets[0].sent, [{ type: "HELLO", protocol: "aurelia.scene/1", role: "provider", client_id: "consilium", token: "t0ken" }]);
  assert.equal(link.send({ type: "SYNC_FOCUS" }), false, "not before Aurelia has answered");
  say(sockets[0], { type: "WELCOME", protocol: "aurelia.scene/1", hud_online: false });
  assert.deepEqual(link.status(), { state: "ready", hud: false, reason: "" });
  say(sockets[0], { type: "PRESENCE", hud_online: true });
  assert.equal(link.send({ type: "SCENE_RESOLVE", storyline_id: "s" }), true);
  assert.deepEqual(sockets[0].sent[1], { type: "SCENE_RESOLVE", storyline_id: "s" });
  say(sockets[0], { type: "USER_ACTION", storyline_id: "s", source_window: "w", action_id: "a" });
  say(sockets[0], { type: "ERROR", code: "invalid_message", message: "No." });
  sockets[0].onmessage({ data: "not json" });
  sockets[0].onmessage({ data: "[1]" });
  assert.deepEqual(frames.map((frame) => frame.type), ["USER_ACTION", "ERROR"]);
  assert.deepEqual(changes, ["connecting", "ready", "ready+hud"]);
});

test("without Aurelia it waits and looks again", async () => {
  const { link, sockets, changes, state, fire, say } = bench({ bus: null });
  link.start();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(sockets.length, 0);
  assert.equal(link.status().state, "absent");
  await fire(8000);
  assert.equal(state.reads, 2);
  state.bus = { url: SCENE_BUS_URL, token: "t" };
  await fire(8000);
  sockets[0].onopen();
  say(sockets[0], { type: "WELCOME", hud_online: true });
  assert.equal(link.status().state, "ready");
  // Aurelia quits: the link drops and is found again when it is back.
  sockets[0].close();
  assert.deepEqual(link.status(), { state: "absent", hud: false, reason: "" });
  assert.equal(link.send({}), false);
  await fire(3000);
  assert.equal(sockets.length, 2);
  assert.deepEqual(changes, ["connecting", "ready+hud", "absent", "connecting"]);
});

test("a refusal is reported with Aurelia's reason", async () => {
  const { link, sockets, settle, say, due } = bench();
  link.start();
  await settle();
  sockets[0].onopen();
  say(sockets[0], { type: "ERROR", code: "bad_token", message: "That token is not this bus's." });
  sockets[0].close();
  assert.deepEqual(link.status(), { state: "refused", hud: false, reason: "That token is not this bus's." });
  assert.ok(due.some((entry) => entry.ms === 3000), "a stale file is read again soon");
});

test("Aurelia on another port is named, not dialled", async () => {
  const { link, sockets, settle } = bench({ bus: { url: "ws://127.0.0.1:9000", token: "t" } });
  link.start();
  await settle();
  assert.equal(sockets.length, 0);
  assert.equal(link.status().state, "refused");
  assert.match(link.status().reason, /9000.*only on ws:\/\/127\.0\.0\.1:8765/);
});

test("a bus that never answers is given up on, and stop ends everything", async () => {
  const { link, sockets, settle, fire, due } = bench();
  link.start();
  await settle();
  sockets[0].onopen();
  await fire(5000);
  assert.equal(sockets[0].closed, true);
  await fire(3000);
  assert.equal(sockets.length, 2);
  link.stop();
  assert.equal(sockets[1].closed, true);
  assert.equal(due.length, 0, "nothing is left to fire");
  assert.equal(link.status().state, "absent");
});

test("a stopped or replaced socket cannot greet, change presence or deliver an answer", async () => {
  const { link, sockets, frames, changes, settle, say, due } = bench();
  link.start();
  await settle();
  const old = sockets[0];
  old.close = () => {}; // Closing is asynchronous on the desktop.
  link.stop();
  assert.equal(due.length, 0);
  old.onopen();
  assert.deepEqual(old.sent, []);
  link.start();
  await settle();
  const active = sockets[1];
  say(active, { type: "WELCOME", hud_online: true });
  assert.equal(link.status().state, "connecting", "wait for our greeting");
  active.onopen();
  say(active, { type: "WELCOME", hud_online: true });
  assert.equal(due.length, 0);
  link.stop();
  link.start();
  await settle();
  const newest = sockets[2];
  newest.onopen();
  say(newest, { type: "WELCOME", hud_online: true });
  const count = changes.length;
  for (const stale of [old, active]) {
    say(stale, { type: "WELCOME" });
    say(stale, { type: "PRESENCE", hud_online: false });
    say(stale, { type: "USER_ACTION", action_id: "late" });
    stale.onerror();
    stale.onclose();
  }
  assert.equal(changes.length, count);
  assert.equal(due.length, 0);
  assert.equal(link.status().hud, true);
  say(newest, { type: "USER_ACTION", action_id: "current" });
  assert.deepEqual(frames, [{ type: "USER_ACTION", action_id: "current" }]);
});

test("a stalled greeting or socket error reconnects once without waiting for close", async () => {
  const { link, sockets, settle, say, fire, due } = bench();
  link.start();
  await settle();
  sockets[0].close = () => {};
  sockets[0].onopen();
  await fire(5000);
  say(sockets[0], { type: "WELCOME", hud_online: true });
  assert.equal(link.status().state, "absent");
  await fire(3000);
  sockets[1].send = () => { throw new Error("disconnected while greeting"); };
  sockets[1].close = () => { throw new Error("already gone"); };
  sockets[1].onopen();
  assert.deepEqual(due.map((entry) => entry.ms), [3000]);
  await fire(3000);
  sockets[2].onopen();
  say(sockets[2], { type: "WELCOME", hud_online: true });
  sockets[2].onerror();
  sockets[2].onclose();
  assert.equal(link.send({}), false);
  assert.deepEqual(due.map((entry) => entry.ms), [3000]);
  link.stop();
  assert.deepEqual(due, []);
});

test("a mismatched scene protocol refuses the session and keeps its slower retry", async () => {
  const { link, sockets, settle, say, due, fire } = bench();
  link.start();
  await settle();
  sockets[0].onopen();
  say(sockets[0], { type: "WELCOME", protocol: "aurelia.scene/2", hud_online: true });
  say(sockets[0], { type: "WELCOME", hud_online: true });
  assert.equal(link.status().state, "refused");
  assert.equal(link.status().hud, false);
  assert.equal(link.send({}), false);
  assert.deepEqual(due.map((entry) => entry.ms), [20000]);
  await fire(20000);
  sockets[1].onopen();
  say(sockets[1], { type: "WELCOME", protocol: "aurelia.scene/1", hud_online: true });
  assert.equal(link.status().state, "ready");
});

test("a closing, closed or failed socket cannot report delivery and reconnects once without a close event", async () => {
  for (const failure of ["closing", "closed", "throw"]) {
    const { link, sockets, state, frames, settle, say, due, fire } = bench();
    link.start();
    await settle();
    const old = sockets[0];
    old.readyState = 1;
    old.onopen();
    say(old, { type: "WELCOME", hud_online: true });
    old.close = () => {}; // The platform may delay the close event indefinitely.
    let attempted = 0;
    old.send = () => {
      attempted++;
      if (failure === "throw") throw new Error("connection lost");
    };
    if (failure !== "throw") old.readyState = failure === "closing" ? 2 : 3;
    assert.equal(link.send({ type: "SCENE_SPAWN" }), false, failure);
    assert.equal(attempted, failure === "throw" ? 1 : 0);
    assert.deepEqual(link.status(), { state: "absent", hud: false, reason: "" });
    assert.equal(link.send({ type: "SYNC_FOCUS" }), false);
    assert.deepEqual(due.map((item) => item.ms), [3000]);
    state.bus = { url: SCENE_BUS_URL, token: "renewed" };
    await fire(3000);
    const live = sockets[1];
    live.readyState = 1;
    live.onopen();
    say(live, { type: "WELCOME", hud_online: true });
    say(old, { type: "USER_ACTION", action_id: "late" });
    old.onclose();
    old.onerror();
    assert.deepEqual(frames, []);
    assert.deepEqual(due, []);
    assert.equal(live.sent[0].token, "renewed");
    assert.equal(live.sent.length, 1, "a reconnect does not resend the failed frame");
    assert.equal(link.send({ type: "SYNC_FOCUS" }), true);
    link.stop();
  }
});

test("a local serialization error leaves a healthy HUD connection available", async () => {
  const { link, sockets, settle, say, due } = bench();
  link.start();
  await settle();
  const live = sockets[0];
  live.onopen();
  say(live, { type: "WELCOME", hud_online: true });
  const broken = {};
  broken.cycle = broken;
  assert.equal(link.send(broken), false);
  assert.equal(link.send({ type: "SYNC_FOCUS" }), true);
  assert.deepEqual(live.sent.map(item => item.type), ["HELLO", "SYNC_FOCUS"]);
  assert.deepEqual(due, []);
  link.stop();
});

test("the bus can keep a poll while the HUD is away but cannot answer or point at it", async () => {
  const { link, sockets, settle, say, due } = bench({ onMessage: (frame) => hud.receive(frame) });
  const votes = [];
  const hud = createCardHud({
    send: link.send,
    dispatch: (conversation, card, action, payload) => {
      votes.push([conversation, card.id, action, payload]);
      return { ok: true };
    },
  });
  const { widget } = parseWidget(JSON.stringify({
    widget_id: "visit", title: "Visit", type: "poll", lifecycle_state: "ready", version: 1, source_run_id: "trip",
    data: { question: "When?", options: [{ id: "am", label: "Morning" }, { id: "pm", label: "Afternoon" }] },
  }));
  link.start();
  await settle();
  const bus = sockets[0];
  bus.onopen();
  say(bus, { type: "WELCOME", hud_online: false });
  assert.equal(hud.show("chat", widget).ok, true);
  const { storyline_id } = bus.sent[1];
  const focus = { type: "SYNC_FOCUS", storyline_id, source_window: "visit", focus_key: "am", active: true };
  const vote = { type: "USER_ACTION", storyline_id, source_window: "visit", version: 1, action_id: "vote", payload: { options: ["am"] } };
  say(bus, vote);
  say(bus, { type: "PRESENCE", hud_online: true });
  say(bus, { type: "PRESENCE", hud_online: false });
  say(bus, focus);
  say(bus, vote);
  await settle();
  assert.deepEqual(votes, []);
  assert.equal(hud.focused("chat", "visit", 1), null);
  assert.equal(link.status().state, "ready");
  assert.deepEqual(due, []);

  say(bus, { type: "PRESENCE", hud_online: true });
  say(bus, focus);
  say(bus, vote);
  await settle();
  assert.equal(hud.focused("chat", "visit", 1), "am");
  assert.deepEqual(votes, [["chat", "visit", "vote", { options: ["am"] }]]);
  say(bus, { type: "PRESENCE", hud_online: false });
  say(bus, { type: "SCENE_RESOLVE", storyline_id, resolved_by: "ttl" });
  assert.equal(hud.status("chat", "visit").on, false, "bus cleanup still reaches the card");
  link.stop();
});

test("a closing socket cannot finish a greeting or deliver input before its close event", async () => {
  for (const readyState of [2, 3]) {
    for (const greeted of [true, false]) {
      const { link, sockets, frames, settle, say, due, fire } = bench();
      link.start();
      await settle();
      const old = sockets[0];
      old.readyState = 1;
      old.onopen();
      if (greeted) say(old, { type: "WELCOME", hud_online: true });
      old.readyState = readyState;
      old.close = () => {};
      if (!greeted) say(old, { type: "WELCOME", hud_online: true });
      say(old, { type: "USER_ACTION", action_id: "late" });
      assert.deepEqual(frames, []);
      assert.deepEqual(link.status(), { state: "absent", hud: false, reason: "" });
      old.onclose();
      assert.deepEqual(due.map(item => item.ms), [3000]);
      await fire(3000);
      assert.equal(sockets.length, 2);
      link.stop();
    }
  }
});
