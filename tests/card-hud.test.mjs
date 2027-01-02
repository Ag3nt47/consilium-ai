import assert from "node:assert/strict";
import test from "node:test";
import { createCardHud } from "../src/card-hud.mjs";
import { cardStoryline } from "../src/card-scene.mjs";
import { actionLine, createActionRouter, indexWidgets, parseWidget } from "../src/genui.mjs";
import { parseScene, wireStoryline } from "../src/scene.mjs";

const conversation = "conversation-1";
const fence = (value, lang = "widget") => "```" + lang + "\n" + JSON.stringify(value) + "\n```";
const envelope = (widget_id, type, version, data, more = {}) => ({ widget_id, type, version, title: "A card", lifecycle_state: "ready", source_run_id: "task-1", data, ...more });
const said = (id, sender, text, ts = 1000) => ({ id, sender, kind: "message", text, ts, conversation });
const card = (source) => { const parsed = parseWidget(JSON.stringify(source)); assert.equal(parsed.ok, true, parsed.error); return parsed.widget; };
const settle = () => new Promise((resolve) => setImmediate(resolve));

const POLL = { question: "Which store?", options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }] };
const TABLE = { columns: ["Endpoint", "p95 ms"], rows: [["/thumb", 61], ["/render", 480]] };
const REFUSED = { "unknown-action": "This widget cannot send that.", "not-ready": "This widget is not ready for an answer.", superseded: "A newer version of this widget is further down the chat. Answer that one.", answered: "This widget was already answered.", failed: "That could not be sent. Try again." };

/**
 * The hub with a link that records what it is handed, and the card's real router over the
 * conversation's real index, the way the app wires them (WidgetCard.tsx).
 */
function bench(events = []) {
  const state = { events, up: true, sent: [], lines: [], changes: 0, quiet: false, now: 0, due: new Set() };
  const router = createActionRouter({
    index: () => indexWidgets(state.events),
    deliver: (event) => {
      state.lines.push(actionLine(event));
      // The line is the person's own message in the conversation, as it is after a click.
      state.events = [...state.events, said(`h${state.events.length}`, "human", actionLine(event), 5000)];
    },
  });
  const hud = createCardHud({
    send: (message) => { if (state.up) state.sent.push(message); return state.up; },
    dispatch: async (_conversation, widget, action, payload) => {
      const result = await router.dispatch(widget, action, payload);
      return result.ok ? { ok: true } : { ok: false, reason: REFUSED[result.reason] };
    },
    captionsOnly: () => state.quiet,
    onChange: () => { state.changes += 1; },
  });
  const from = (id, action_id, version, payload) => ({
    type: "USER_ACTION", storyline_id: wireStoryline(conversation, cardStoryline(id)), source_window: id, action_id, version, ...(payload ? { payload } : {}),
  });
  return { state, hud, from, sync: () => hud.sync(conversation, indexWidgets(state.events)) };
}

test("a card goes to the HUD when the person asks, as one window named for the card", () => {
  const { state, hud } = bench();
  const table = card(envelope("latency", "table", 2, TABLE));
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "" });
  assert.deepEqual(hud.show(conversation, table), { ok: true });
  assert.equal(state.sent.length, 1);
  const [scene] = state.sent;
  assert.equal(scene.type, "SCENE_SPAWN");
  assert.equal(scene.storyline_id, wireStoryline(conversation, "card.latency"));
  assert.deepEqual(scene.windows.map((window) => [window.id, window.component, window.version]), [["latency", "table", 2]]);
  assert.equal(parseScene(JSON.stringify(scene)).ok, true, "what is sent is a scene Aurelia's schema takes");
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 2, note: "" });
  assert.equal(hud.status("conversation-2", "latency").on, false, "the same id in another conversation is another card");
  // While Consilium is reading replies aloud, Aurelia is asked to caption and not speak.
  state.quiet = true;
  hud.show(conversation, card(envelope("other", "table", 1, TABLE)));
  assert.equal(state.sent[1].briefing.voice, "off");
  assert.equal("voice" in state.sent[0].briefing, false);
});

test("what cannot be shown is not sent, and nothing waits for Aurelia", () => {
  const { state, hud } = bench();
  for (const [source, why] of [
    [envelope("d", "diagram", 1, { code: "graph TD; A-->B" }), /Mermaid/],
    [envelope("m", "model", 1, { parts: [{ shape: "box", size: [1, 2, 3] }] }), /3D model/],
    [envelope("l", "table", 1, {}, { lifecycle_state: "loading" }), /still loading/],
    [envelope("e", "table", 1, { message: "Timed out." }, { lifecycle_state: "error" }), /failure/],
    [envelope("big", "chart", 1, { kind: "line", series: [{ name: "a", points: [[1, 1e30]] }] }), /must be at most/],
  ]) {
    const shown = hud.show(conversation, card(source));
    assert.equal(shown.ok, false, source.widget_id);
    assert.match(shown.reason, why);
    assert.equal(hud.status(conversation, source.widget_id).on, false);
  }
  assert.equal(state.sent.length, 0);
  state.up = false;
  const table = card(envelope("latency", "table", 1, TABLE));
  assert.deepEqual(hud.show(conversation, table), { ok: false, reason: "Aurelia is not running." });
  assert.equal(hud.status(conversation, "latency").on, false);
  // Aurelia comes back: nothing was kept to send.
  state.up = true;
  hud.sync(conversation, indexWidgets([said("e1", "claude", fence(envelope("latency", "table", 2, TABLE)))]));
  assert.equal(state.sent.length, 0);
});

test("a newer version in the conversation updates the card on the HUD in place", () => {
  const first = envelope("latency", "table", 1, TABLE);
  const { state, hud, sync } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));
  sync();
  assert.equal(state.sent.length, 1, "the version that is on the HUD is not sent again");
  // Written out whole.
  state.events = [...state.events, said("e2", "gpt", fence(envelope("latency", "table", 2, { ...TABLE, rows: [["/thumb", 58], ["/render", 455]] })))];
  sync();
  // Made by an edit that restates only what changed.
  state.events = [...state.events, said("e3", "claude", fence({ widget_id: "latency", version: 3, set: { title: "Latency, after the fix", "data.rows[0]": ["/thumb", 40] } }, "widget-edit"))];
  sync();
  sync();
  assert.equal(state.sent.length, 3);
  for (const scene of state.sent) {
    assert.equal(scene.storyline_id, state.sent[0].storyline_id, "the same storyline");
    assert.equal(scene.windows[0].id, "latency", "the same window");
  }
  assert.deepEqual(state.sent.map((scene) => scene.windows[0].version), [1, 2, 3]);
  assert.deepEqual(state.sent[1].windows[0].payload.rows, [["/thumb", 58], ["/render", 455]]);
  assert.equal(state.sent[2].windows[0].title, "Latency, after the fix");
  assert.deepEqual(state.sent[2].windows[0].payload.rows, [["/thumb", 40], ["/render", 455]]);
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 3, note: "" });
  // Another conversation's card with the same id is not this one.
  hud.sync("conversation-2", indexWidgets([said("x1", "claude", fence(envelope("latency", "table", 9, TABLE)))]));
  assert.equal(state.sent.length, 3);
  // A card nobody put on the HUD is never sent, however new.
  state.events = [...state.events, said("e4", "claude", fence(envelope("other", "table", 5, TABLE)))];
  sync();
  assert.equal(state.sent.length, 3);
});

test("a newer version that has nothing to draw leaves the window as it is", () => {
  const first = envelope("latency", "table", 1, TABLE);
  const { state, hud, sync } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));
  state.events = [...state.events, said("e2", "claude", fence(envelope("latency", "table", 2, {}, { lifecycle_state: "loading" })))];
  sync();
  sync();
  assert.equal(state.sent.length, 1);
  assert.match(hud.status(conversation, "latency").note, /^The HUD still shows version 1\. Version 2 was not sent: A card that is still loading/);
  state.events = [...state.events, said("e3", "claude", fence(envelope("latency", "table", 3, TABLE)))];
  sync();
  assert.equal(state.sent.length, 2);
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 3, note: "" });
});

test("closing the window on the HUD ends the updates", () => {
  const first = envelope("latency", "table", 1, TABLE);
  const { state, hud, sync } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));
  const wire = state.sent[0].storyline_id;
  assert.equal(hud.receive({ type: "SYNC_FOCUS", storyline_id: wire, source_window: "latency", focus_key: "/thumb", active: true }), true);
  assert.equal(hud.status(conversation, "latency").on, true);
  assert.equal(hud.receive({ type: "WINDOW_CLOSED", storyline_id: wire, window_id: "latency", reason: "user" }), true);
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "Closed on the HUD." });
  // Aurelia then ends the storyline; that last message is still this card's, and says nothing new.
  assert.equal(hud.receive({ type: "SCENE_RESOLVE", storyline_id: wire, summary_badge: "A card", resolved_by: "user" }), true);
  state.events = [...state.events, said("e2", "claude", fence(envelope("latency", "table", 2, TABLE)))];
  sync();
  assert.equal(state.sent.length, 1, "nothing more is sent for it");
  // The person may put it back.
  assert.equal(hud.show(conversation, card(envelope("latency", "table", 2, TABLE))).ok, true);
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 2, note: "" });
  // A storyline that folds away by itself is over too.
  hud.receive({ type: "SCENE_RESOLVE", storyline_id: wire, resolved_by: "ttl" });
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "Folded away on the HUD after going unanswered." });
  // What is not about a card of this hub is left for the scene chip.
  assert.equal(hud.receive({ type: "WINDOW_CLOSED", storyline_id: wireStoryline(conversation, "deploy-4411"), window_id: "metric" }), false);
  assert.equal(hud.receive({ type: "ERROR", code: "rate_limited", message: "Slow down." }), false);
});

test("a card asks Aurelia to keep it until it is closed, and sets no clock of its own", () => {
  // The person put it there to look at. Aurelia's default would fold it away after five minutes.
  const first = envelope("latency", "table", 1, TABLE);
  const { state, hud } = bench([said("e1", "claude", fence(first))]);
  const real = { set: globalThis.setTimeout, every: globalThis.setInterval };
  let clocks = 0;
  globalThis.setTimeout = (...given) => { clocks += 1; return real.set(...given); };
  globalThis.setInterval = (...given) => { clocks += 1; return real.every(...given); };
  try {
    assert.deepEqual(hud.show(conversation, card(first)), { ok: true });
  } finally {
    globalThis.setTimeout = real.set;
    globalThis.setInterval = real.every;
  }
  assert.equal(clocks, 0);
  assert.equal(state.sent[0].ttl_seconds, null);
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 1, note: "" });
  // What ends it is Aurelia saying so.
  assert.equal(hud.receive({ type: "SCENE_RESOLVE", storyline_id: state.sent[0].storyline_id, resolved_by: "ttl" }), true);
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "Folded away on the HUD after going unanswered." });
});

test("Aurelia's refusal is said on the card, and the link dropping forgets every card", () => {
  const first = envelope("latency", "table", 1, TABLE);
  const { state, hud, sync } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));
  const wire = state.sent[0].storyline_id;
  hud.receive({ type: "ERROR", code: "too_many_storylines", message: "Too many storylines are open. Resolve one first.", storyline_id: wire });
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "Aurelia did not show this: Too many storylines are open. Resolve one first." });
  // A refused update leaves the version before it on the HUD, and is not tried again.
  hud.show(conversation, card(first));
  state.events = [...state.events, said("e2", "claude", fence(envelope("latency", "table", 2, { columns: ["Endpoint", "p95 ms"], rows: [["/thumb", 1], ["/thumb", 2]] })))];
  sync();
  hud.receive({ type: "ERROR", code: "invalid_message", message: "No.", storyline_id: wire });
  assert.deepEqual(hud.status(conversation, "latency"), { on: true, version: 1, note: "The HUD still shows version 1. Aurelia refused the newer one: No." });
  const before = state.sent.length;
  sync();
  assert.equal(state.sent.length, before);
  hud.receive({ type: "ERROR", code: "unknown_storyline", message: "No such storyline is open.", storyline_id: wire });
  assert.equal(hud.status(conversation, "latency").on, true, "a refusal that is not about the card changes nothing");
  hud.reset();
  assert.deepEqual(hud.status(conversation, "latency"), { on: false, version: 0, note: "" });
  state.events = [...state.events, said("e3", "claude", fence(envelope("latency", "table", 3, TABLE)))];
  sync();
  assert.equal(state.sent.length, before, "a card from before the link dropped is not followed");
});

test("an answer on the HUD goes through the card's own router and leaves as the card's own line", async () => {
  const first = envelope("store", "poll", 1, POLL);
  const { state, hud, from, sync } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));
  assert.equal(hud.receive(from("store", "vote", 1, { options: ["redis"] })), true);
  await settle();
  assert.deepEqual(state.lines, ['WIDGET-ACTION: {"action":"vote","payload":{"options":["redis"]},"version":1,"widget_id":"store"}']);
  assert.equal(hud.status(conversation, "store").note, "");
  // The card was answered, here or there: a second answer for the same version is not sent.
  hud.receive(from("store", "vote", 1, { options: ["mem"] }));
  await settle();
  assert.equal(state.lines.length, 1);
  assert.equal(hud.status(conversation, "store").note, "An answer given on the HUD was not sent: This widget was already answered.");
  // The very same answer again is the same click twice: nothing more is sent, and nothing is wrong.
  hud.receive(from("store", "vote", 1, { options: ["redis"] }));
  await settle();
  assert.equal(state.lines.length, 1);
  assert.equal(hud.status(conversation, "store").note, "");

  // A newer version replaces it; an answer that was given in the old one is refused as in the chat.
  state.events = [...state.events, said("e2", "claude", fence(envelope("store", "poll", 2, { ...POLL, question: "Which store, then?" })))];
  hud.receive(from("store", "vote", 1, { options: ["mem"] }));
  await settle();
  assert.equal(state.lines.length, 1);
  assert.equal(hud.status(conversation, "store").note, "An answer given on the HUD was not sent: A newer version of this widget is further down the chat. Answer that one.");
  sync();
  assert.deepEqual(hud.status(conversation, "store"), { on: true, version: 2, note: "" });
  hud.receive(from("store", "vote", 2, { options: ["mem"] }));
  await settle();
  assert.equal(state.lines[1], 'WIDGET-ACTION: {"action":"vote","payload":{"options":["mem"]},"version":2,"widget_id":"store"}');

  // What the card could not have sent never reaches the router.
  for (const frame of [
    from("store", "vote", 3, { options: ["mem"] }),
    from("store", "vote", 2, { options: ["tape"] }),
    from("store", "approve_once", 2),
    { ...from("store", "vote", 2, { options: ["mem"] }), command: "calc.exe" },
    { ...from("store", "vote", 2, { options: ["mem"] }), version: undefined },
  ]) {
    hud.receive(frame);
    await settle();
    assert.equal(state.lines.length, 2);
    assert.match(hud.status(conversation, "store").note, /^An answer given on the HUD was not sent: /);
  }
});

test("a HUD action from another conversation cannot answer this card", async () => {
  const first = envelope("store", "poll", 1, POLL);
  const { state, hud, from } = bench([said("e1", "claude", fence(first))]);
  hud.show(conversation, card(first));

  const foreign = {
    ...from("store", "vote", 1, { options: ["redis"] }),
    storyline_id: wireStoryline("conversation-2", cardStoryline("store")),
  };
  assert.equal(hud.receive(foreign), false);
  await settle();
  assert.deepEqual(state.lines, []);
  assert.deepEqual(hud.status(conversation, "store"), { on: true, version: 1, note: "" });

  assert.equal(hud.receive(from("store", "vote", 1, { options: ["redis"] })), true);
  await settle();
  assert.deepEqual(state.lines, ['WIDGET-ACTION: {"action":"vote","payload":{"options":["redis"]},"version":1,"widget_id":"store"}']);
});

test("an approval answered on the HUD is the person's reply to the AI, and a stale card takes no answer", async () => {
  const ask = envelope("gate", "approval", 1, { action: "Push the build to staging", risk: "medium", command: "deploy --env staging" });
  const { state, hud, from } = bench([said("e1", "claude", fence(ask))]);
  hud.show(conversation, card(ask));
  assert.equal(state.sent[0].windows[0].severity, "warning");
  hud.receive(from("gate", "approve_once", 1));
  await settle();
  // One line of chat, the same as the button under the card sends. Nothing else left this hub.
  assert.deepEqual(state.lines, ['WIDGET-ACTION: {"action":"approve_once","payload":{},"version":1,"widget_id":"gate"}']);
  assert.equal(state.sent.length, 1);
  hud.receive(from("gate", "reject", 1));
  await settle();
  assert.equal(state.lines.length, 1, "one answer for each version");

  const old = envelope("old", "approval", 1, { action: "Rotate the certificate", risk: "high" }, { lifecycle_state: "stale" });
  const stale = bench([said("e1", "claude", fence(old))]);
  stale.hud.show(conversation, card(old));
  assert.equal(stale.state.sent[0].windows[0].severity, "neutral");
  stale.hud.receive(stale.from("old", "approve_once", 1));
  await settle();
  assert.deepEqual(stale.state.lines, []);
  assert.equal(stale.hud.status(conversation, "old").note, "An answer given on the HUD was not sent: This widget is not ready for an answer.");
});

test("a pointer crosses the link by key on the four interactive cards, never as an answer", async () => {
  for (const [kind, data, key] of [
    ["poll", POLL, "redis"],
    ["form", { fields: [{ id: "city", label: "City", value: "A private entry" }] }, "city"],
    ["diff", { changes: [{ id: "ttl", before: "60", after: "300" }] }, "ttl"],
    ["approval", { action: "Check the build", risk: "medium" }, "approve_once"],
  ]) {
    const { state, hud } = bench();
    const widget = card(envelope("target", kind, 1, data));
    const point = (active) => hud.point(conversation, "target", 1, key, active);
    assert.equal(point(true), false, "no implicit Show on HUD");
    assert.ok(hud.show(conversation, widget).ok);
    const wire = state.sent[0].storyline_id;
    const focus = { type: "SYNC_FOCUS", storyline_id: wire, source_window: "target", focus_key: key, active: true };
    assert.equal(point(true), true);
    assert.equal(point(true), false, "repeated focus is quiet");
    assert.equal(point(false), true);
    assert.deepEqual(state.sent.slice(1), [focus, { ...focus, active: false }], "only a checked key is sent");
    assert.equal(parseScene(JSON.stringify(focus)).ok, true);
    let highlights = 0;
    const stop = hud.subscribeFocus(() => { highlights++; });
    hud.receive({ ...focus, lock: true });
    assert.equal(hud.focused(conversation, "target", 1), key);
    assert.equal(hud.focused("another", "target", 1), null);
    assert.equal(hud.focused(conversation, "target", 2), null);
    hud.receive({ ...focus, active: false, lock: false });
    assert.equal(hud.focused(conversation, "target", 1), null);
    assert.equal(highlights, 2);
    stop();
    await settle();
    assert.equal(state.sent.length, 3, "incoming focus is never echoed");
    assert.deepEqual(state.lines, [], "focus is never a vote, submission, change or approval");
  }
});

test("focus is limited to the visible target and ignores malformed frames and stale leaves", () => {
  const { state, hud } = bench();
  hud.show(conversation, card(envelope("store", "poll", 1, POLL)));
  const frame = { type: "SYNC_FOCUS", storyline_id: state.sent[0].storyline_id, source_window: "store", focus_key: "redis" };
  const selected = () => hud.focused(conversation, "store", 1);
  for (const change of [{ active: "yes" }, { lock: 1 }, { source_window: "other" }, { version: 1 }, { focus_key: "unknown" }, { payload: {} }]) {
    assert.ok(hud.receive({ ...frame, ...change }));
    assert.equal(selected(), null);
  }
  assert.equal(hud.point("another", "store", 1, "redis", true), false);
  assert.equal(hud.point(conversation, "store", 2, "redis", true), false);
  assert.equal(hud.point(conversation, "store", 1, "unknown", true), false);
  hud.receive(frame);
  hud.receive({ ...frame, focus_key: "mem" });
  hud.receive({ ...frame, active: false });
  assert.equal(selected(), "mem", "a late leave cannot unlight a new target");
  assert.equal(hud.point(conversation, "store", 1, "mem", true), true);
  assert.equal(hud.point(conversation, "store", 1, "redis", false), false);
  hud.clearFocus();
  assert.equal(selected(), null);
  assert.ok(hud.status(conversation, "store").on, "a HUD presence change preserves the bus's scene");
});

test("a replacement, close, disconnect or focus in another card clears the old highlight", () => {
  const { state, hud, sync } = bench();
  const one = envelope("store", "poll", 1, POLL);
  const two = envelope("other", "poll", 1, POLL);
  for (const source of [one, two]) hud.show(conversation, card(source));
  const point = (index) => hud.receive({ type: "SYNC_FOCUS", storyline_id: state.sent[index].storyline_id,
    source_window: state.sent[index].windows[0].id, focus_key: "mem" });
  point(0);
  point(1);
  assert.equal(hud.focused(conversation, "store", 1), null);
  assert.equal(hud.focused(conversation, "other", 1), "mem");
  hud.receive({ type: "WINDOW_CLOSED", storyline_id: state.sent[1].storyline_id, window_id: "other" });
  assert.equal(hud.focused(conversation, "other", 1), null);
  point(0);
  state.events = [said("1", "claude", fence(one)), said("2", "claude", fence({ ...one, version: 2 }))];
  sync();
  assert.equal(hud.focused(conversation, "store", 2), null);
  assert.equal(hud.point(conversation, "store", 1, "mem", true), false);
  point(2);
  assert.equal(hud.focused(conversation, "store", 2), "mem");
  hud.reset();
  assert.equal(hud.focused(conversation, "store", 2), null);
  assert.equal(hud.point(conversation, "store", 2, "mem", true), false);
});

test("an approval that reuses a displayed ID and version cannot share its pointer or answer", async () => {
  const first = envelope("gate", "approval", 1, { action: "Check the build", risk: "low" });
  const next = envelope("gate", "approval", 1, { action: "Publish the build", risk: "high" });
  const { state, hud, from, sync } = bench([said("e1", "claude", fence(first))]);
  const displayed = card(first);
  displayed.origin = { eventId: "e1", source: JSON.stringify(first) };
  hud.show(conversation, displayed);
  const frame = { type: "SYNC_FOCUS", storyline_id: state.sent[0].storyline_id, source_window: "gate", focus_key: "approve_once" };
  const selected = () => hud.focused(conversation, "gate", 1);
  hud.receive(frame);
  sync();
  assert.equal(selected(), "approve_once", "the original message stays interactive");

  state.events.push(said("e2", "claude", fence(next)));
  sync();
  assert.equal(selected(), null, "the earlier approval must not highlight the new one");
  assert.equal(hud.point(conversation, "gate", 1, "approve_once", true), false);
  hud.receive(frame);
  assert.equal(selected(), null);
  const blocked = hud.status(conversation, "gate");
  assert.ok(blocked.replaced);
  assert.match(blocked.note, /earlier card/i);
  hud.receive(from("gate", "approve_once", 1));
  await settle();
  assert.deepEqual(state.lines, []);
  assert.deepEqual(hud.status(conversation, "gate"), blocked);
  assert.equal(state.sent.length, 1, "the replacement is not sent automatically");

  state.events.push(said("e3", "claude", fence({ ...next, version: 2 })));
  sync();
  assert.deepEqual(hud.status(conversation, "gate"), { on: true, version: 2, note: "" });
  hud.receive(from("gate", "reject", 2));
  await settle();
  assert.deepEqual(state.lines, ['WIDGET-ACTION: {"action":"reject","payload":{},"version":2,"widget_id":"gate"}']);
});

test("a changed source or message at the same version requires closing the earlier HUD card", () => {
  const poll = envelope("store", "poll", 1, POLL);
  for (const [id, replacement] of [
    ["e1", { ...poll, title: "A different poll" }],
    ["e2", poll],
  ]) {
    const { state, hud, sync } = bench([said("e1", "claude", fence(poll))]);
    const displayed = card(poll);
    displayed.origin = { eventId: "e1", source: JSON.stringify(poll) };
    hud.show(conversation, displayed);
    state.events = [said(id, "claude", fence(replacement))];
    sync();
    sync();
    assert.ok(hud.status(conversation, "store").replaced);
    assert.equal(hud.show(conversation, card(replacement)).ok, false);
    assert.equal(state.sent.length, 1);
    hud.receive({ type: "WINDOW_CLOSED", storyline_id: state.sent[0].storyline_id, window_id: "store" });
    assert.equal(hud.show(conversation, card(replacement)).ok, true);
    assert.deepEqual(hud.status(conversation, "store"), { on: true, version: 1, note: "" });
  }
});
