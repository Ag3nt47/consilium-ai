import assert from "node:assert/strict";
import test from "node:test";
import { SCENE_BUS_URL, createSceneLink } from "../src/aurelia-link.mjs";

/** Timers the test turns by hand, and a socket that records what it is sent. */
function bench({ bus = { url: SCENE_BUS_URL, token: "t0ken" } } = {}) {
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
    onMessage: (frame) => frames.push(frame),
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
