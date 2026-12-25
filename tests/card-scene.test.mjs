import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { COMPONENT_OF, NOT_CARRIED, cardAnswer, cardStoryline, cardWindow, sceneFromCard } from "../src/card-scene.mjs";
import { WIDGET_TYPES, actionEvent, actionLine, parseWidget } from "../src/genui.mjs";
import { MAX_STORYLINE_ID, parseScene, toWire, wireStoryline } from "../src/scene.mjs";

const load = (name) => JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8"));
// What Consilium's checker emits for 32 real cards (Aurelia's file, copied unchanged), and what
// Aurelia's own Python makes of each (scripts/aurelia-card-scenes.mjs).
const cards = load("aurelia-scene/consilium-cards.json").cards.map((entry) => entry.card);
const expected = load("aurelia-card-scenes.json").cards;
const card = (source) => { const parsed = parseWidget(JSON.stringify(source)); assert.equal(parsed.ok, true, parsed.error); return parsed.widget; };
const envelope = (widget_id, type, data, more = {}) => ({ widget_id, type, version: 1, title: "A card", lifecycle_state: "ready", source_run_id: "task-1", data, ...more });

test("the JavaScript translation says exactly what Aurelia's Python says, card by card", () => {
  assert.equal(cards.length, 32);
  assert.equal(expected.length, cards.length, "run scripts/aurelia-card-scenes.mjs again: the cards have changed");
  const seen = { window: 0, line: 0, refused: 0 };
  cards.forEach((one, index) => {
    const theirs = expected[index];
    assert.equal(theirs.id, one.id, "run scripts/aurelia-card-scenes.mjs again: the cards have changed");
    const ours = sceneFromCard(one, { storylineId: cardStoryline(one.id) });
    if (theirs.error !== undefined) {
      assert.deepEqual(ours, { ok: false, error: theirs.error }, one.id);
      seen.refused += 1;
      return;
    }
    assert.equal(ours.ok, true, `${one.id}: ${ours.error}`);
    assert.deepStrictEqual(ours.scene, theirs.scene, one.id);
    // The same fields in the same order, too: the two say it letter for letter.
    assert.equal(JSON.stringify(ours.scene), JSON.stringify(theirs.scene), one.id);
    // And Consilium's own check of Aurelia's schema passes what it is about to send.
    const checked = parseScene(JSON.stringify(ours.scene));
    assert.equal(checked.ok, true, `${one.id}: ${checked.error}`);
    assert.equal(parseScene(JSON.stringify(toWire(ours.scene, "conversation-1"))).ok, true, `${one.id}: named for the bus`);
    seen[ours.scene.windows ? "window" : "line"] += 1;
  });
  assert.deepEqual(seen, { window: 27, line: 2, refused: 3 });
});

test("every kind of card is either carried or said not to be", () => {
  // A dashboard is Consilium's own layout of other cards, the sixteenth type. Aurelia's
  // translation has never heard of it, and this file says only what Aurelia's says, so it is in
  // neither list: it gets no window, and each card it arranges can go to the HUD by itself.
  const kinds = Object.keys(WIDGET_TYPES).filter((type) => type !== "dashboard");
  assert.equal(kinds.length, Object.keys(WIDGET_TYPES).length - 1);
  for (const type of kinds) {
    assert.equal(Object.hasOwn(COMPONENT_OF, type) !== Object.hasOwn(NOT_CARRIED, type), true, type);
  }
  assert.deepEqual(Object.keys(NOT_CARRIED).sort(), ["diagram", "model"]);
  assert.equal(Object.keys(COMPONENT_OF).length, 13);
  // The 32 cards cover all fifteen kinds that hold data, so the comparison above leaves none out.
  assert.deepEqual([...new Set(cards.map((one) => one.type))].sort(), kinds.sort());
  const board = card(envelope("board", "dashboard", { items: ["latency"] }));
  assert.deepEqual(cardWindow(board), { ok: false, reason: '"dashboard" is not a kind of card the HUD knows.' });
  assert.deepEqual(sceneFromCard(board, { storylineId: cardStoryline(board.id) }), { ok: false, error: '"dashboard" is not a kind of card the HUD knows.' });
});

test("a card has a window to show, or a reason it has none", () => {
  for (const one of cards) {
    const goes = cardWindow(one);
    const made = sceneFromCard(one, { storylineId: cardStoryline(one.id) });
    assert.equal(goes.ok, Boolean(made.ok && made.scene.windows), one.id);
    if (!goes.ok) assert.ok(goes.reason.length > 10, one.id);
  }
  assert.equal(cardWindow(cards.find((one) => one.type === "diagram")).reason, NOT_CARRIED.diagram);
  assert.match(cardWindow(cards.find((one) => one.state === "loading")).reason, /still loading/);
  assert.match(cardWindow(cards.find((one) => one.state === "error")).reason, /failure/);
  assert.equal(cardWindow(cards.find((one) => one.state === "stale")).ok, true, "an out-of-date card can still be looked at");
  assert.deepEqual(sceneFromCard(null, { storylineId: "card.x" }), { ok: false, error: "A card is one JSON object." });
  assert.deepEqual(sceneFromCard({ ...cards[0], type: "hologram" }, { storylineId: "card.x" }), { ok: false, error: '"hologram" is not a kind of card the HUD knows.' });
  assert.deepEqual(sceneFromCard({ ...cards[0], title: "" }, { storylineId: "card.x" }), { ok: false, error: "A card needs an id and a title." });
  assert.deepEqual(sceneFromCard({ ...cards[0], data: null }, { storylineId: "card.x" }), { ok: false, error: "A card that is ready needs its data." });
});

test("what Aurelia's contract is stricter about is refused here, with the reason", () => {
  // Consilium asks only that a number is finite. Aurelia draws none beyond a million million million.
  const huge = card(envelope("big", "chart", { kind: "line", series: [{ name: "Stars", points: [[1, 1e30]] }] }));
  assert.equal(sceneFromCard(huge, { storylineId: "card.big" }).error, "windows[0].payload.series[0].points[0][1] must be at most 1000000000000000000.");
  const count = card(envelope("count", "stats", { items: [{ label: "Stars", value: 1e30 }] }));
  assert.equal(sceneFromCard(count, { storylineId: "card.count" }).error, "windows[0].payload.items[0].value is not a value Aurelia accepts there.");
  // JavaScript's date parsing lets the thirtieth of February through; the calendar does not.
  const day = card(envelope("plan", "timeline", { items: [{ id: "a", label: "Ship", start: "2026-02-30" }] }));
  assert.equal(sceneFromCard(day, { storylineId: "card.plan" }).error, "windows[0].payload.items[0].start is not a day on the calendar, written YYYY-MM-DD.");
});

test("a card's storyline is named for the card and stays within the length a storyline may have", () => {
  assert.equal(cardStoryline("deploy-gate"), "card.deploy-gate");
  const long = `a${"b".repeat(63)}`;
  const other = `a${"b".repeat(62)}c`;
  for (const id of ["x", "a".repeat(43), "a".repeat(44), long, other]) {
    const name = cardStoryline(id);
    assert.ok(name.length <= MAX_STORYLINE_ID, id);
    assert.match(name, /^card\.[A-Za-z0-9._:-]+$/);
    assert.ok(wireStoryline("conversation-1", name).length <= 64, "with the conversation's mark it is still an id Aurelia takes");
    assert.equal(cardStoryline(id), name, "the same card is always the same storyline");
  }
  assert.equal(cardStoryline("a".repeat(43)), `card.${"a".repeat(43)}`);
  assert.notEqual(cardStoryline(long), cardStoryline(other), "two long ids that differ at the end stay apart");
  const made = sceneFromCard(card(envelope(long, "table", { columns: ["A"], rows: [["1"]] })), { storylineId: cardStoryline(long) });
  assert.equal(made.ok, true, made.error);
  assert.equal(made.scene.windows[0].id, long, "the window keeps the card's whole id");
});

// ---------------------------------------------------------------------------------------------
// Answers.

const conversation = "conversation-1";
const answerFor = (one, action_id, payload, more = {}) => ({
  type: "USER_ACTION", storyline_id: wireStoryline(conversation, cardStoryline(one.id)), source_window: one.id, action_id,
  version: one.version, ...(payload === undefined ? {} : { payload }), ...more,
});
const read = (one, message) => cardAnswer(message, { conversation, storylineId: cardStoryline(one.id), card: one });
/** The line a click on the card in the chat sends for the same answer. */
const chatLine = (one, action, payload) => actionLine(actionEvent(one, action, payload));
const lineFrom = (one, message) => { const got = read(one, message); assert.equal(got.ok, true, got.reason); return actionLine(actionEvent(one, got.action, got.payload)); };

const poll = card(envelope("store", "poll", { question: "Which stores?", multiple: true, options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }, { id: "disk", label: "Disk" }] }));
const single = card(envelope("one", "poll", { question: "Which store?", options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }] }));
const form = card(envelope("order", "form", { fields: [
  { id: "width", label: "Width (mm)", kind: "number", value: 205, required: true },
  { id: "rim", label: "Rim", kind: "select", options: ["15", "16"] },
  { id: "note", label: "Note", kind: "textarea" },
  { id: "who", label: "For", kind: "text", required: true },
  { id: "rush", label: "Rush", kind: "checkbox" },
] }));
const diff = card(envelope("edits", "diff", { changes: [{ id: "ttl", before: "60", after: "300" }, { id: "store", before: "mem", after: "redis" }, { id: "warm", after: "warm = true" }] }));
const approval = card(envelope("gate", "approval", { action: "Push the build to staging", risk: "medium" }, { version: 3 }));

test("an answer on the HUD is the line a click on the card in the chat sends", () => {
  assert.equal(lineFrom(poll, answerFor(poll, "vote", { options: ["mem", "disk"] })), chatLine(poll, "vote", { options: ["mem", "disk"] }));
  assert.equal(lineFrom(poll, answerFor(poll, "vote", { options: ["mem", "disk"] })),
    'WIDGET-ACTION: {"action":"vote","payload":{"options":["mem","disk"]},"version":1,"widget_id":"store"}');
  const values = { width: 215, rim: "16", note: "Two lines.\nThe second.", who: "Ada", rush: true };
  assert.equal(lineFrom(form, answerFor(form, "submit", { values })), chatLine(form, "submit", { values }));
  // A number field left empty is said as empty text, on both surfaces.
  const blank = card(envelope("opt", "form", { fields: [{ id: "n", label: "Count", kind: "number" }] }));
  assert.equal(lineFrom(blank, answerFor(blank, "submit", { values: { n: "" } })), chatLine(blank, "submit", { values: { n: "" } }));
  const decided = { accepted: ["ttl", "warm"], rejected: ["store"] };
  assert.equal(lineFrom(diff, answerFor(diff, "apply_changes", decided)), chatLine(diff, "apply_changes", decided));
  assert.equal(lineFrom(diff, answerFor(diff, "apply_changes", { accepted: ["warm", "ttl"], rejected: ["store"] })), chatLine(diff, "apply_changes", decided), "said in the card's order");
  for (const answer of ["approve_once", "approve_session", "reject"]) {
    assert.equal(lineFrom(approval, answerFor(approval, answer)), chatLine(approval, answer));
  }
  assert.equal(lineFrom(approval, answerFor(approval, "approve_once")), 'WIDGET-ACTION: {"action":"approve_once","payload":{},"version":3,"widget_id":"gate"}');
  // Aurelia's own examples of each answer, read for a card of that shape.
  const theirs = load("aurelia-scene/user-action-vote.json");
  const store = card(envelope("card_store", "poll", { question: "Which?", options: [{ id: "disk", label: "Disk" }, { id: "mem", label: "Memory" }] }));
  assert.deepEqual(cardAnswer({ ...theirs, storyline_id: wireStoryline(conversation, cardStoryline(store.id)) }, { conversation, storylineId: cardStoryline(store.id), card: store }),
    { ok: true, action: "vote", payload: { options: ["disk"] } });
});

test("an answer is refused unless the card in the chat could have sent it", () => {
  const no = (one, message, why) => { const got = read(one, message); assert.equal(got.ok, false, why); assert.ok(got.reason.length > 10, why); return got.reason; };
  // Which card, which version.
  assert.match(no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), storyline_id: wireStoryline("conversation-2", cardStoryline(poll.id)) }, "another conversation"), /another card/);
  assert.match(no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), source_window: "elsewhere" }, "another window"), /another card/);
  assert.match(no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), version: 2 }, "another version"), /version/);
  const { version: _version, ...unversioned } = answerFor(poll, "vote", { options: ["mem"] });
  assert.match(no(poll, unversioned, "no version"), /version/);
  // What kind of card answers with what.
  no(poll, answerFor(poll, "approve_once"), "a vote is not an approval");
  no(approval, answerFor(approval, "vote", { options: ["mem"] }), "an approval is not a vote");
  no(approval, answerFor(approval, "run_command"), "not one of the three answers");
  no(approval, answerFor(approval, "approve_once", { command: "rm -rf build" }), "an approval's answer carries nothing");
  no(card(envelope("t", "table", { columns: ["A"], rows: [["1"]] })), answerFor({ id: "t", version: 1 }, "vote", { options: ["a"] }), "a table asks nothing");
  // The task buttons are not sent from the HUD, so they are not taken from it either.
  no(card(envelope("tree", "tree", { nodes: [{ id: "a", label: "Build", status: "running" }] })), answerFor({ id: "tree", version: 1 }, "pause_task", { node: "a" }), "a tree's buttons");
  no(poll, answerFor(poll, "request_change", { text: "Add a fourth store" }), "a change request is typed in the chat");
  // A vote.
  no(poll, answerFor(poll, "vote"), "no payload");
  no(poll, answerFor(poll, "vote", { options: [] }), "nothing picked");
  no(poll, answerFor(poll, "vote", { options: ["tape"] }), "not one of the options");
  no(poll, answerFor(poll, "vote", { options: ["mem", "mem"] }), "one option twice");
  no(poll, answerFor(poll, "vote", { options: ["mem"], comment: "also this" }), "something beside the options");
  no(single, answerFor(single, "vote", { options: ["mem", "redis"] }), "two answers to a vote that takes one");
  // A form.
  const good = { width: 215, rim: "16", note: "", who: "Ada", rush: false };
  assert.equal(read(form, answerFor(form, "submit", { values: good })).ok, true);
  no(form, answerFor(form, "submit", { values: { ...good, password: "hunter2" } }), "a field the form does not have");
  const { rush: _rush, ...short } = good;
  no(form, answerFor(form, "submit", { values: short }), "a field left out");
  no(form, answerFor(form, "submit", { values: { ...good, who: "" } }), "a required field left empty");
  no(form, answerFor(form, "submit", { values: { ...good, width: "" } }), "a required number left empty");
  no(form, answerFor(form, "submit", { values: { ...good, width: "wide" } }), "text where a number goes");
  no(form, answerFor(form, "submit", { values: { ...good, rim: "17" } }), "not one of the choices");
  no(form, answerFor(form, "submit", { values: { ...good, rush: "yes" } }), "text where a tick goes");
  no(form, answerFor(form, "submit", { values: { ...good, who: "x".repeat(301) } }), "longer than the form's line allows");
  no(form, answerFor(form, "submit", { values: { ...good, who: "two\nlines" } }), "a line break in a one-line field");
  assert.equal(read(form, answerFor(form, "submit", { values: { ...good, note: "x".repeat(2000) } })).ok, true);
  no(form, answerFor(form, "submit", { values: { ...good, note: "x".repeat(2001) } }), "longer than the form's box allows");
  no(form, answerFor(form, "submit", { values: good, also: true }), "something beside the values");
  // A form that asks for a secret never becomes a card, so it never reaches the HUD from here.
  assert.equal(parseWidget(JSON.stringify(envelope("s", "form", { fields: [{ id: "api_key", label: "Key" }] }))).ok, false);
  // A review.
  no(diff, answerFor(diff, "apply_changes", { accepted: ["ttl"], rejected: ["store"] }), "a change left undecided");
  no(diff, answerFor(diff, "apply_changes", { accepted: ["ttl", "warm", "store"], rejected: ["store"] }), "a change decided twice");
  no(diff, answerFor(diff, "apply_changes", { accepted: ["ttl", "warm", "other"], rejected: [] }), "a change that is not in the card");
  no(diff, answerFor(diff, "apply_changes", { accepted: ["ttl", "warm", "store"] }), "no rejected list");
  // The contract's own bounds, before any of that.
  assert.match(no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), command: "calc.exe" }, "a field the contract does not have"), /contract/);
  no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), version: 0 }, "a version below 1");
  no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), version: 1.5 }, "a version that is not whole");
  no(poll, { ...answerFor(poll, "vote", { options: ["mem"] }), type: "SCENE_SPAWN" }, "another message");
  no(poll, null, "nothing");
});
