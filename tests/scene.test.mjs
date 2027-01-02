import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  MAX_ACTION_PAYLOAD_CHARS, MAX_STORYLINE_ID, SCENE_ACTION_PREFIX, actionFromAurelia, deliverChoice, describeScene, fromWire, indexScenes,
  isSceneLanguage, parseScene, parseSceneFence, pendingScenes, readSceneActionLine, readUserAction, sceneActionLine, sceneText, toWire, wireStoryline,
} from "../src/scene.mjs";
import schema from "../src/aurelia-scene-schema.mjs";
import { cardStoryline } from "../src/card-scene.mjs";

const FIXTURES = new URL("./fixtures/aurelia-scene/", import.meta.url);
const text = (name) => readFileSync(new URL(name, FIXTURES), "utf8");
const load = (name) => JSON.parse(text(name));
const manifest = load("manifest.json");
const fence = (value, lang = "scene") => "```" + lang + "\n" + (typeof value === "string" ? value : JSON.stringify(value)) + "\n```";
const message = (id, sender, body, ts = 1000) => ({ id, sender, kind: "message", text: body, ts });

test("the check agrees with Aurelia's own fixtures", () => {
  let checked = 0;
  for (const entry of manifest) {
    if (entry.schema !== "scene.schema.json") continue;
    const raw = load(entry.file);
    const parsed = parseScene(text(entry.file));
    // What only Aurelia sends is refused here whatever its shape.
    const ours = ["SCENE_SPAWN", "SYNC_FOCUS", "SCENE_RESOLVE"].includes(raw.type);
    assert.equal(parsed.ok, entry.valid && ours, `${entry.file}: ${parsed.ok ? "passed" : parsed.error}`);
    checked += 1;
  }
  assert.ok(checked >= 18);
});

test("a refusal says what is wrong in a sentence", () => {
  const why = (name) => parseScene(text(`invalid/${name}.json`)).error;
  assert.match(why("styled-payload"), /is not part of a scene\. A scene says what things mean, never how they look\./);
  assert.match(why("unknown-component"), /component must be one of: chart_diff, split_diff/);
  assert.match(why("remote-image"), /image is not written the way Aurelia expects/);
  assert.match(why("action-with-command"), /actions\[0\]\.\w+ is not part of a scene/);
  assert.match(why("focus-without-key"), /is missing "focus_key"/);
  assert.equal(parseScene("").error, "The scene block is empty.");
  assert.match(parseScene("{not json").error, /^The scene is not valid JSON/);
  assert.match(parseScene(text("user-action.json")).error, /^Only Aurelia sends USER_ACTION/);
  assert.match(parseScene('{"type":"<b>"}').error, /^A scene message needs a "type"/);
  assert.match(parseScene("[]").error, /empty/);
  assert.match(parseScene(JSON.stringify(Array(9).fill(load("sync-focus.json")))).error, /at most 8/);
  const long = { ...load("scene-resolve.json"), storyline_id: "s".repeat(MAX_STORYLINE_ID + 1) };
  assert.match(parseScene(JSON.stringify(long)).error, /storyline_id is longer/);
});

test("one fence may carry a few messages, and the writer cannot name its own provider", () => {
  const parsed = parseScene(JSON.stringify([{ ...load("scene-spawn-minimal.json"), provider: "aurelia" }, load("sync-focus.json")]));
  assert.equal(parsed.ok, true);
  assert.deepEqual(parsed.messages.map((item) => item.type), ["SCENE_SPAWN", "SYNC_FOCUS"]);
  assert.equal("provider" in parsed.messages[0], false);
});

test("chat scenes cannot open, focus or resolve a HUD card", () => {
  for (const file of ["scene-spawn.json", "sync-focus.json", "scene-resolve.json"]) {
    const reserved = { ...load(file), storyline_id: cardStoryline("deploy") };
    const source = JSON.stringify(reserved);
    assert.equal(parseScene(source).ok, true, "the shared wire contract still accepts card names");
    assert.match(parseSceneFence(source).error, /reserved for HUD cards/);
    const events = [message("e1", "gpt", fence(source))];
    assert.deepEqual(pendingScenes(events, { now: 1001, sent: new Set() }), [], file);
    assert.equal(indexScenes(events).size, 0);
  }
});

test("a reserved name rejects the entire fence but leaves adjacent scenes intact", () => {
  const safe = { ...load("scene-spawn-minimal.json"), storyline_id: "cardinal.1" };
  const reserved = { ...load("scene-resolve.json"), storyline_id: cardStoryline("a".repeat(64)) };
  const mixed = [load("scene-spawn.json"), reserved];
  assert.match(parseSceneFence(JSON.stringify(mixed)).error, /reserved for HUD cards/);
  const events = [message("e1", "gpt", fence(mixed, "aurelia-scene") + "\n" + fence(safe))];
  assert.deepEqual([...indexScenes(events).keys()], ["cardinal.1"]);
  const due = pendingScenes(events, { now: 1001, sent: new Set() });
  assert.deepEqual(due.map(item => item.messages), [[safe]]);
});

test("the copied contract is Aurelia's, whole", () => {
  assert.equal(schema.$id, "https://aurelia.local/wire/scene/v1/scene.schema.json");
  assert.equal(schema.oneOf.length, 5);
  assert.equal(isSceneLanguage("Scene"), true);
  assert.equal(isSceneLanguage("aurelia-scene"), true);
  assert.equal(isSceneLanguage("widget"), false);
});

test("a storyline is named for its conversation on the bus", () => {
  const a = wireStoryline("conversation-a", "story-1");
  const b = wireStoryline("conversation-b", "story-1");
  assert.notEqual(a, b);
  assert.match(a, /^c[0-9a-f]{8}\.story-1$/);
  assert.ok(wireStoryline("x", "s".repeat(MAX_STORYLINE_ID)).length <= 64);
  assert.equal(fromWire(a, "conversation-a"), "story-1");
  assert.equal(fromWire(a, "conversation-b"), null);
  assert.equal(fromWire(undefined, "conversation-a"), null);
  const sent = toWire(load("sync-focus.json"), "conversation-a");
  assert.equal(sent.storyline_id, wireStoryline("conversation-a", "story_9042"));
  assert.equal(parseScene(JSON.stringify(sent)).ok, true, "the marked name is still a valid id");
  // While Consilium reads the reply aloud itself, Aurelia is asked to caption and not speak.
  const quiet = toWire(load("scene-spawn-minimal.json"), "conversation-a", { captionsOnly: true });
  assert.deepEqual(quiet.briefing, { voice: "off" });
  assert.equal(parseScene(JSON.stringify(quiet)).ok, true);
  const told = toWire(load("scene-spawn.json"), "conversation-a", { captionsOnly: true });
  assert.equal(told.briefing.voice, "off");
  assert.equal(told.briefing.beats.length, 4);
  assert.equal("briefing" in toWire(load("sync-focus.json"), "conversation-a", { captionsOnly: true }), false);
  const original = load("scene-spawn.json");
  toWire(original, "conversation-a", { captionsOnly: true });
  assert.equal(original.briefing.voice, "auto", "the original is left alone");
});

test("a scene is described in words, one line for each element a link can name", () => {
  const scene = describeScene(load("scene-spawn.json"));
  assert.equal(scene.title, "Latency spike on the edge gateway");
  assert.deepEqual(scene.windows.map((window) => [window.id, window.kind, window.rows.length]),
    [["win_metric", "chart", 4], ["win_events", "timeline", 2], ["win_commit", "card", 4], ["win_actions", "choices", 3]]);
  assert.deepEqual(scene.windows[0].rows[2], { key: "09:10", name: "09:10", text: "09:10: Live 48 ms, Prev 7d 13 ms" });
  assert.equal(scene.windows[1].rows[0].text, "09:10 Deploy v2.4.1 (commit_8a3f)");
  assert.equal(scene.links[0].text, "Latency Delta: 09:10 ↔ Related Events: Deploy v2.4.1 (causal suspect)");
  assert.equal(scene.links[1].text, "Related Events: Deploy v2.4.1 ↔ Suspect change (same entity)");
  assert.equal(scene.beats.length, 4);
  const plain = sceneText([load("scene-spawn.json"), load("scene-resolve.json")]);
  assert.match(plain, /^Latency spike on the edge gateway\n/);
  assert.match(plain, /\nLatency Delta \(chart, warning\)\n {2}09:00: Live 13 ms, Prev 7d 12 ms\n/);
  assert.match(plain, /\nLinked:\n {2}Latency Delta: 09:10/);
  assert.match(plain, /\n {2}Choice: Propose rollback\n/);
  assert.match(plain, /\nResolved: Spike traced to Deploy v2\.4\.1/);
  assert.doesNotMatch(plain, /[{}]|"type"/, "no JSON reaches the reader");
  for (const name of ["scene-spawn-map.json", "scene-spawn-minimal.json", "scene-spawn-triage.json", "scene-spawn-loose-ends.json"]) {
    assert.ok(sceneText([load(name)]).length > 10, name);
    assert.doesNotMatch(sceneText([load(name)]), /base64|undefined|\[object/, name);
  }
});

test("the conversation's record of its storylines", () => {
  const events = [
    message("e1", "claude", `Looking.\n${fence(load("scene-spawn-triage.json"))}`),
    message("e2", "claude", `Here it is.\n${fence(load("scene-spawn.json"))}\nSee the chart.`),
    message("e3", "human", "thanks"),
    message("e4", "gpt", fence(load("scene-spawn-minimal.json"))),
    message("e5", "gpt", fence(load("invalid/styled-payload.json"))),
    message("e6", "gpt", "```scene\n{\"type\":\"SCENE_SPAWN\""),
  ];
  const stories = indexScenes(events);
  assert.deepEqual([...stories.keys()], ["story_9042", "ab-1"]);
  const story = stories.get("story_9042");
  assert.equal(story.author, "claude");
  assert.equal(story.title, "Latency spike on the edge gateway");
  assert.deepEqual([...story.windows.keys()], ["win_metric", "win_events", "win_commit", "win_actions"]);
  assert.equal(story.resolved, null);
  const ended = indexScenes([...events, message("e7", "claude", fence(load("scene-resolve.json")))]);
  assert.equal(ended.get("story_9042").resolved, "Spike traced to Deploy v2.4.1 — rolled back");
  // It comes back: a new storyline under the old name.
  const again = indexScenes([...events, message("e7", "claude", fence(load("scene-resolve.json"))), message("e8", "gpt", fence(load("scene-spawn-triage.json")))]);
  assert.equal(again.get("story_9042").resolved, null);
  assert.equal(again.get("story_9042").windows.size, 0);
  assert.equal(again.get("story_9042").author, "gpt");
});

test("only a new message is sent to Aurelia by itself, and only once", () => {
  const events = [
    message("old", "claude", fence(load("scene-spawn-minimal.json")), 1_000),
    message("new", "claude", `${fence(load("scene-spawn.json"))}\ntext\n${fence(load("sync-focus.json"))}\n${fence({ a: 1 }, "widget")}`, 500_000),
    message("bad", "claude", fence(load("invalid/styled-payload.json")), 500_000),
    { id: "sys", sender: "system", kind: "system", text: fence(load("scene-spawn.json")), ts: 500_000 },
  ];
  const sent = new Set();
  const due = pendingScenes(events, { now: 510_000, sent });
  assert.deepEqual(due.map((item) => [item.key, item.author, item.messages[0].type]), [["new#0", "claude", "SCENE_SPAWN"], ["new#1", "claude", "SYNC_FOCUS"]]);
  due.forEach((item) => sent.add(item.key));
  assert.deepEqual(pendingScenes(events, { now: 510_000, sent }), []);
  assert.deepEqual(pendingScenes(events, { now: 900_000, sent: new Set() }), []);
});

test("a click in Aurelia becomes one line for the AI that sent the scene", () => {
  const stories = indexScenes([message("e1", "claude", fence(load("scene-spawn.json")))]);
  const wire = { ...load("user-action.json"), storyline_id: wireStoryline("conv-1", "story_9042") };
  const action = actionFromAurelia(wire, "conv-1", stories);
  assert.equal(action.author, "claude");
  assert.equal(action.line, `${SCENE_ACTION_PREFIX} {"action_id":"rollback","label":"Propose rollback","storyline_id":"story_9042","window":"win_actions"}`);
  assert.deepEqual(readSceneActionLine(action.line), { storyline_id: "story_9042", window: "win_actions", action_id: "rollback", label: "Propose rollback" });
  assert.equal(readSceneActionLine("SCENE-ACTION: nope"), null);
  assert.equal(readSceneActionLine("hello"), null);
  assert.equal(readSceneActionLine(sceneActionLine({ storyline_id: "a", window: "b", action_id: "c" })).label, "");
  // Not this conversation's storyline, not a deck, not a choice in it: nothing is said.
  assert.equal(actionFromAurelia(wire, "conv-2", stories), null);
  assert.equal(actionFromAurelia({ ...wire, source_window: "win_metric", action_id: "09:10" }, "conv-1", stories), null);
  assert.equal(actionFromAurelia({ ...wire, action_id: "format-disk" }, "conv-1", stories), null);
  assert.equal(actionFromAurelia({ ...wire, storyline_id: wireStoryline("conv-1", "other") }, "conv-1", stories), null);
});

test("a day and a time are checked against the calendar and the clock, as Aurelia checks them", () => {
  const plan = (start, end) => parseScene(JSON.stringify({ type: "SCENE_SPAWN", storyline_id: "s", windows: [{ id: "w", component: "schedule", title: "Plan", payload: { items: [{ id: "a", label: "Build", start, ...(end ? { end } : {}) }] } }] }));
  assert.equal(plan("2026-02-28", "2026-03-01").ok, true);
  assert.equal(plan("2024-02-29").ok, true);
  assert.equal(plan("2026-02-29").error, "windows[0].payload.items[0].start is not a day on the calendar, written YYYY-MM-DD.");
  assert.equal(plan("2026-13-01").ok, false);
  assert.equal(plan("2026-04-31").ok, false);
  assert.equal(plan("2026-04-30", "2026-00-10").error, "windows[0].payload.items[0].end is not a day on the calendar, written YYYY-MM-DD.");
  const read = (at) => parseScene(JSON.stringify({ type: "SCENE_SPAWN", storyline_id: "s", hypothesis: "Read at a time.", briefing: { sources: [{ label: "metrics", at }] } }));
  for (const at of ["2026-05-01T09:10:00Z", "2026-05-01t09:10:00.250+02:00", "2026-05-01 09:10:00-0530", "2026-12-31T23:59:60Z"]) assert.equal(read(at).ok, true, at);
  for (const at of ["2026-05-01", "2026-05-01T09:10:00", "2026-02-30T09:10:00Z", "2026-05-01T24:00:00Z", "2026-05-01T09:60:00Z", "2026-05-01T09:10:60Z", "yesterday"]) {
    assert.equal(read(at).error, "briefing.sources[0].at is not a date and time with its zone.", at);
  }
});

test("a zone offset cannot turn an invalid local clock into a valid briefing time", () => {
  const read = (at) => parseScene(JSON.stringify({
    type: "SCENE_SPAWN", storyline_id: "s", hypothesis: "Observed.",
    briefing: { sources: [{ label: "metrics", at }] },
  }));
  // Each of these would normalize to the last minute of the UTC day.
  for (const time of ["24:59:00+01:00", "23:60:00+00:01", "24:59:60+01:00", "23:60:60+00:01"]) {
    assert.equal(read("2026-12-31T" + time).error, "briefing.sources[0].at is not a date and time with its zone.", time);
  }
  for (const at of ["2027-01-01T00:29:60+00:30", "2026-12-31T18:29:60-05:30", "2027-01-01T00:30:00+00:30"]) {
    assert.equal(read(at).ok, true, at);
  }
  assert.equal(read("2027-01-01T00:30:60+00:30").ok, false);
});

test("an answer from Aurelia is read whole or not at all", () => {
  // Aurelia's own examples of an answer, good and bad, are told apart the way Aurelia does.
  let checked = 0;
  for (const entry of manifest) {
    const raw = load(entry.file);
    if (raw.type !== "USER_ACTION") continue;
    assert.equal(readUserAction(raw) !== null, entry.valid, entry.file);
    checked += 1;
  }
  assert.equal(checked, 7);
  assert.deepEqual(readUserAction(load("user-action.json")), { storyline_id: "story_9042", source_window: "win_actions", action_id: "rollback", version: null, payload: null });
  assert.deepEqual(readUserAction(load("user-action-form.json")), {
    storyline_id: "story_cache_change", source_window: "card_window", action_id: "submit", version: 1,
    payload: { values: { day: "Tomorrow", hour: 22, notify: true, reason: "Quiet hour.\nNobody is deploying." } },
  });
  assert.deepEqual(readUserAction(load("user-action-approval.json")).payload, null);

  const answer = { type: "USER_ACTION", storyline_id: "s", source_window: "w", action_id: "vote" };
  assert.notEqual(readUserAction({ ...answer, version: 1 }), null);
  assert.notEqual(readUserAction({ ...answer, version: 1_000_000 }), null);
  for (const version of [0, -1, 1.5, 1_000_001, "2", null, true]) assert.equal(readUserAction({ ...answer, version }), null, `version ${version}`);
  // A field the contract does not have, or one missing, or another kind of message.
  assert.equal(readUserAction({ ...answer, run: "rm -rf" }), null);
  assert.equal(readUserAction({ ...answer, provider: "aurelia" }), null);
  assert.equal(readUserAction({ type: "USER_ACTION", storyline_id: "s", action_id: "vote" }), null);
  assert.equal(readUserAction({ ...answer, type: "WINDOW_CLOSED" }), null);
  assert.equal(readUserAction({ ...answer, action_id: "has spaces" }), null);
  for (const other of [null, undefined, "USER_ACTION", 7, [answer]]) assert.equal(readUserAction(other), null);
  // What goes with an answer: up to eight named values, each a plain value, a list of names,
  // or one flat set of plain values.
  const withPayload = (payload) => readUserAction({ ...answer, payload });
  assert.deepEqual(withPayload({ options: ["a", "b"] }).payload, { options: ["a", "b"] });
  assert.deepEqual(withPayload({}).payload, {});
  assert.equal(withPayload([]), null);
  assert.equal(withPayload("mem"), null);
  assert.equal(withPayload(null), null);
  assert.equal(withPayload({ "bad key": 1 }), null);
  assert.equal(withPayload({ options: ["has spaces"] }), null);
  assert.equal(withPayload({ options: [1] }), null);
  assert.equal(withPayload({ options: Array.from({ length: 65 }, (_, at) => `o${at}`) }), null);
  assert.equal(withPayload({ values: { a: { b: 1 } } }), null);
  assert.equal(withPayload({ values: { a: ["x"] } }), null);
  assert.equal(withPayload({ values: { a: null } }), null);
  assert.equal(withPayload({ values: Object.fromEntries(Array.from({ length: 33 }, (_, at) => [`f${at}`, at])) }), null);
  assert.equal(withPayload({ note: "x".repeat(2001) }), null);
  assert.equal(withPayload({ note: "bell\u0007" }), null);
  assert.equal(withPayload({ count: 1e19 }), null);
  // Each value may be within its own bound and the whole still too much to pass on.
  const big = { values: { a: "x".repeat(1990), b: "y".repeat(1990) } };
  assert.equal(JSON.stringify(big).length > MAX_ACTION_PAYLOAD_CHARS, true);
  assert.equal(withPayload(big), null);
  const fits = { values: { a: "x".repeat(1990), b: "y".repeat(1900) } };
  assert.equal(JSON.stringify(fits).length <= MAX_ACTION_PAYLOAD_CHARS, true);
  assert.deepEqual(withPayload(fits).payload, fits);
  // What is read is a copy: changing the message afterwards changes nothing that was read.
  const sent = { ...answer, payload: { options: ["a"] } };
  const read = readUserAction(sent);
  sent.payload.options.push("b");
  assert.deepEqual(read.payload, { options: ["a"] });
});

test("a deck's click may name its version, and carries nothing else", () => {
  const stories = indexScenes([message("e1", "claude", fence(load("scene-spawn.json")))]);
  const wire = { ...load("user-action.json"), storyline_id: wireStoryline("conv-1", "story_9042") };
  assert.equal(actionFromAurelia({ ...wire, version: 2 }, "conv-1", stories).line, actionFromAurelia(wire, "conv-1", stories).line);
  assert.equal(actionFromAurelia({ ...wire, payload: { options: ["rollback"] } }, "conv-1", stories), null);
  assert.equal(actionFromAurelia({ ...wire, payload: {} }, "conv-1", stories), null);
  assert.equal(actionFromAurelia({ ...wire, version: 0 }, "conv-1", stories), null);
  assert.equal(actionFromAurelia({ ...wire, extra: true }, "conv-1", stories), null);
});

test("the example in the documentation is a scene Aurelia would accept the shape of", () => {
  const doc = readFileSync(new URL("../docs/AURELIA_SCENES.md", import.meta.url), "utf8");
  const parsed = parseScene(doc.split("```scene\n")[1].split("\n```")[0]);
  assert.equal(parsed.ok, true, parsed.error);
  assert.equal(describeScene(parsed.messages[0]).links[0].text, "Latency: 09:10 ↔ Related events: Deploy v2.4.1 (causal suspect)");
});

test("a choice shows as made only while it is on its way or was sent", async () => {
  const known = { chosen: "", unsent: "" };
  let fail;
  const sending = deliverChoice(known, "Propose rollback", () => new Promise((_, reject) => { fail = reject; }));
  assert.equal(known.chosen, "Propose rollback");
  fail("no such conversation");
  assert.equal(await sending, false);
  assert.equal(known.chosen, "");
  assert.match(known.unsent, /^Your choice Propose rollback was not sent: no such conversation\./);
  assert.equal(await deliverChoice(known, "Propose rollback", () => undefined), true, "it can be chosen again");
  assert.deepEqual(known, { chosen: "Propose rollback", unsent: "" });

  const chip = readFileSync(new URL("../src/SceneChip.tsx", import.meta.url), "utf8");
  assert.match(chip, /if \(!sent\) \{ answered\.delete\(once\); changed\(\); \}/, "the chip is drawn again with the failure");
  assert.doesNotMatch(chip, /known\.chosen = readSceneActionLine/);
});
