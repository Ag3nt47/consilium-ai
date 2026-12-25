import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { addBelow, createDeliver, putBack } from "../src/deliver.mjs";

const read = (name) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");
const app = read("App.tsx");
const part = (from, to) => app.slice(app.indexOf(from), app.indexOf(to, app.indexOf(from)));

/** A promise and the means to settle it. */
function gate() {
  let open, fail;
  const promise = new Promise((resolve, reject) => { open = resolve; fail = reject; });
  return { promise, open, fail };
}

test("the same thing asked for twice is done once, and both callers hear how it went", async () => {
  const deliver = createDeliver(() => assert.fail("nothing failed"));
  const wait = gate();
  let made = 0;
  const start = () => deliver(async () => { made += 1; return wait.promise; }, { key: "new-chat" });
  const [first, second] = [start(), start()];
  assert.equal(made, 1, "the second click joins the first");
  assert.equal(deliver.sending(), true);
  wait.open("c1");
  assert.deepEqual(await first, { ok: true, value: "c1" });
  assert.deepEqual(await second, { ok: true, value: "c1" });
  assert.equal(deliver.sending(), false);
  await deliver(async () => { made += 1; }, { key: "new-chat" });
  assert.equal(made, 2, "asking again later does it again");
});

test("two different messages may be on their way at once", async () => {
  const deliver = createDeliver(() => assert.fail("nothing failed"));
  const [a, b] = [gate(), gate()];
  const sent = [];
  const first = deliver(async () => { await a.promise; sent.push("a"); });
  const second = deliver(async () => { await b.promise; sent.push("b"); });
  b.open();
  await second;
  assert.equal(deliver.sending(), true);
  a.open();
  await first;
  assert.deepEqual(sent, ["b", "a"]);
  assert.equal(deliver.sending(), false);
});

test("a failure puts things back, is shown once, and does not block the next try", async () => {
  const shown = [];
  const deliver = createDeliver((message) => shown.push(message));
  let back = 0;
  const wait = gate();
  const send = () => deliver(() => wait.promise, { key: "status", back: () => { back += 1; }, failed: (why) => `Couldn't request status: ${why}` });
  const both = [send(), send()];
  wait.fail(new Error("the engine is busy"));
  const [first] = await Promise.all(both);
  assert.equal(first.ok, false);
  assert.equal(back, 1);
  assert.deepEqual(shown, ["Couldn't request status: the engine is busy"]);
  assert.equal(deliver.sending(), false);
  assert.equal((await deliver(async () => "sent", { key: "status" })).ok, true);
  // The app's commands reject with text, and a step that throws at once is no different.
  await deliver(() => { throw "no such conversation"; });
  assert.equal(shown[1], "no such conversation");
});

test("`once` joins a step inside a delivery and passes its failure on", async () => {
  const deliver = createDeliver(() => undefined);
  const wait = gate();
  let opened = 0;
  const open = () => deliver.once("open-chat", () => { opened += 1; return wait.promise; });
  const both = [open(), open()];
  wait.open("c1");
  assert.deepEqual(await Promise.all(both), ["c1", "c1"]);
  assert.equal(opened, 1);
  await assert.rejects(deliver.once("open-chat", async () => { throw new Error("no"); }), /no/);
});

test("a message that was not sent goes back above what was typed since", () => {
  assert.equal(putBack("", "first"), "first");
  assert.equal(putBack("  \n", "first"), "first");
  assert.equal(putBack("typed since", "first"), "first\n\ntyped since");
  assert.equal(putBack("typed since", ""), "typed since", "only its files were unsent");
  assert.equal(putBack("first", "first"), "first", "typed again already");
});

test("text a card puts in the box goes below what is there, once", () => {
  assert.equal(addBelow("", "What does pin 3 do?"), "What does pin 3 do?");
  assert.equal(addBelow("half a thought\n", "What does pin 3 do?"), "half a thought\n\nWhat does pin 3 do?");
  assert.equal(addBelow("half a thought\n\nWhat does pin 3 do?", "What does pin 3 do?"), "half a thought\n\nWhat does pin 3 do?");
});

test("the message box is only ever filled through these two", () => {
  assert.doesNotMatch(app, /draftBox\.current\?\.set\(text\);\s*draftBox\.current\?\.focus/, "a card does not replace what was typed");
  assert.doesNotMatch(app, /setDraft\(text\)/);
  assert.doesNotMatch(app, /setPending\(files\)/, "files attached since stay");
  assert.match(part("async function send(", "async function launchModule"), /setDraft\(putBack\(/);
});

test("every button that sends or makes something joins its own first click and shows a failure", () => {
  assert.match(part("async function send(", "async function launchModule"), /deliver\.once\("open-chat"/);
  for (const [name, next, key] of [
    ["function requestStatus()", "function requestUpdate()", "status-request"],
    ["function requestUpdate()", "async function focusProjects", "update-request"],
    ["function newConversation()", "async function exportCurrent", "new-chat"],
    ["function clearFolder()", "async function setupAgent", "clear-folder"],
  ]) assert.match(part(name, next), new RegExp(`return deliver\\([\\s\\S]*key: "${key}"`), name);
  assert.match(part("async function attachPicked", "// Pasted files"), /catch \(e\) \{\s*setError\(/);
  assert.match(read("tasks.tsx"), /api\.tasksGet\(conversation\)[\s\S]*?\.catch\(\(e\) => \{ if \(active\) setLoadError\(/);
});

test("the command palette acts on the current project folder, load, approvals and turn", () => {
  const palette = part("const paletteCommands = useMemo(", "// Spoken commands");
  const watched = palette.slice(palette.lastIndexOf("], [") + 4, palette.lastIndexOf("])")).split(", ");
  // fullCapacity reads council and pressure, the hints read the inbox, toggleDiscuss reads the turn.
  for (const value of ["council", "pressure", "inbox.waiting", "inbox.refresh", "turn", "members", "current", "discuss"]) {
    assert.ok(watched.includes(value), `${value} is not watched`);
  }
});
