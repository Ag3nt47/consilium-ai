// What a film is doing at any moment is worked out from its data alone, so it can be scrubbed,
// played and saved frame by frame and be the same each time. This holds that to its words, and the
// film card's check to its limits.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { actingAt, blinkAt, filmSounds, mouthAt, shotAt, shotStarts, spokenAt, syllables, valueAt } from "../src/film-plan.mjs";
import { FACE_MOODS, FILM_CUTS, FILM_EFFECTS, FILM_WORDS, filmCast, indexWidgets, parseWidget, widgetText } from "../src/genui.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const envelope = (type, data, more = {}) => JSON.stringify({ widget_id: "x", type, version: 1, title: "X", lifecycle_state: "ready", source_run_id: "t", data, ...more });
const CHIME = { id: "chime", layers: [{ wave: "sine", from: 880, length: 0.5 }] };
const camera = { from: [0, 1, 3], to: [0, 1, 0] };
const raw = (change = () => {}) => {
  const data = {
    cast: [{ id: "mia", widget: "mia-model", name: "Mia", voice: 300 }, { id: "bird", widget: "bird-model" }, { id: "beach", widget: "beach-model" }],
    shots: [
      { id: "one", seconds: 2, set: "beach", camera, actors: [{ who: "mia", acts: [{ play: "walk", face: "happy" }, { at: 1, play: "stand", face: "awe", look: [0, 1] }] }, { who: "bird", on: { who: "mia", part: "hand" } }] },
      { id: "two", seconds: 3, camera: { from: [[0, 0, 1, 4], [2, 0, 1, 2]], to: [0, 1, 0] }, cut: "dissolve", say: [{ at: 0.5, seconds: 2, who: "mia", text: "Hello, little bird!" }], sounds: [{ at: 1, sound: "chime" }] },
    ],
    sounds: [CHIME],
  };
  change(data);
  return data;
};
const film = (change) => { const parsed = parseWidget(envelope("film", raw(change))); assert.ok(parsed.ok, parsed.error); return parsed.widget.data; };
const refused = (change, why) => { const parsed = parseWidget(envelope("film", raw(change))); assert.equal(parsed.ok, false); assert.match(parsed.error, why); };

test("a film's times: which shot, how far in, and the last shot holds", () => {
  const made = film();
  assert.equal(made.seconds, 5);
  assert.deepEqual(shotStarts(made), [0, 2]);
  assert.deepEqual([shotAt(made, 0).index, shotAt(made, 1.99).index, shotAt(made, 2).index, shotAt(made, 99).index, shotAt(made, 99).at], [0, 0, 1, 1, 3]);
  assert.deepEqual(valueAt([[0, 0, 10], [2, 4, 20]], 1), [2, 15]);
  assert.deepEqual([valueAt([[1, 5]], 0), valueAt([[0, 0], [1, 1]], 9), valueAt([[0, 0], [1, 1]], 0.25, true)[0] < 0.25], [[5], [1], true]);
});

test("one movement runs into the next, and a face changes in a few drawings", () => {
  const { acts } = film().shots[0].actors[0];
  const before = actingAt({ acts }, 0.5), during = actingAt({ acts }, 1.1), after = actingAt({ acts }, 1.5);
  assert.deepEqual([before.clips.length, before.mood, before.mix], [1, "happy", 1]);
  assert.deepEqual(during.clips.map((clip) => clip.play), ["walk", "stand"]);
  assert.ok(Math.abs(during.clips[0].weight + during.clips[1].weight - 1) < 1e-9);
  assert.deepEqual([during.was, during.mood], ["happy", "awe"]);
  assert.deepEqual([after.clips.map((clip) => clip.play), after.look], [["stand"], [0, 1]]);
  assert.deepEqual(actingAt({ acts: [] }, 1), { clips: [], mood: "neutral", was: "neutral", mix: 1, look: [0, 0], shut: false });
  const shut = Array.from({ length: 300 }, (_, frame) => blinkAt(1, frame / 30));
  assert.ok(shut.includes(1) && shut.filter((value) => value > 0).length < 40, "it blinks now and then");
});

test("a mouth follows the vowels of the words, and closes when they end", () => {
  assert.deepEqual(syllables("Hello, you").map((one) => (one.rest ? "-" : one.shape)), ["e", "o", "-", "o"]);
  assert.deepEqual(syllables("..."), []);
  const { shots } = film(), line = shots[1].say[0];
  const said = spokenAt(line);
  assert.ok(said.every((one, index) => !index || one.at > said[index - 1].at) && said.at(-1).at + said.at(-1).length <= line.seconds);
  assert.equal(mouthAt(shots[1], "mia", 0.2), "", "before the line");
  assert.equal(mouthAt(shots[1], "bird", 0.55), "", "someone else's line");
  assert.equal(mouthAt(shots[1], "mia", 0.52), "e");
});

test("every sound of a film has its time, and only a character with a voice murmurs", () => {
  const made = film(), sounds = filmSounds(made);
  assert.deepEqual(sounds.filter((one) => one.name === "chime").map((one) => one.at), [3]);
  const murmurs = sounds.filter((one) => one.name === "voice:mia");
  assert.equal(murmurs.length, syllables("Hello, little bird!").filter((one) => !one.rest).length);
  assert.ok(murmurs.every((one) => one.at >= 2.5 && one.at < 4.5));
  assert.ok(sounds.every((one, index) => !index || one.at >= sounds[index - 1].at));
  assert.equal(filmSounds(film((data) => { delete data.cast[0].voice; })).length, 1);
  assert.deepEqual(filmSounds(made), sounds, "the same each time");
});

test("a film past its limits, or about what is not there, falls back to text with the reason", () => {
  refused((data) => { data.shots = Array.from({ length: 41 }, (_, n) => ({ id: `s${n}`, seconds: 1, camera })); }, /at most 40 shots/);
  refused((data) => { data.shots = Array.from({ length: 7 }, (_, n) => ({ id: `s${n}`, seconds: 30, camera })); }, /at most 180 seconds/);
  refused((data) => { data.cast = Array.from({ length: 13 }, (_, n) => ({ id: `c${n}` })); }, /at most 12/);
  for (const seconds of [0, 0.1, 31, "4", undefined]) refused((data) => { data.shots[0].seconds = seconds; }, /length in `seconds`, from 0\.3 to 30/);
  refused((data) => { data.shots[0].set = "moon"; }, /not in the cast: "moon"/);
  refused((data) => { data.shots[0].actors[0].who = "stranger"; }, /not in the cast: "stranger"/);
  refused((data) => { data.shots[0].actors.push({ who: "mia" }); }, /has "mia" twice/);
  refused((data) => { data.shots[0].actors[0].on = { who: "bird" }; }, /is held by/);
  refused((data) => { data.shots[0].actors[0].at = [[0, 0, 0, 0], [5, 0, 0, 0]]; }, /in order and within the shot/);
  refused((data) => { data.shots[0].actors[0].acts[0].face = "smug"; }, /not one of neutral/);
  refused((data) => { data.shots[0].actors[0].glow = 9; }, /from 0 to 2/);
  refused((data) => { delete data.shots[0].camera; }, /needs a camera/);
  refused((data) => { data.shots[0].camera = { ...camera, zoom: 200 }; }, /5 to 120 degrees/);
  refused((data) => { data.shots[1].say[0].at = 8; }, /outside the shot/);
  refused((data) => { data.shots[1].sounds[0].sound = "boom"; }, /a sound the film does not have: "boom"/);
  refused((data) => { data.shots[1].effects = [{ kind: "lens-flare" }]; }, /not one of speed, focus/);
  refused((data) => { data.shots[1].effects = Array.from({ length: 9 }, () => ({ kind: "rain" })); }, /more than 8 effects/);
});

test("what a film leaves out has a plain default, and nothing it was not asked for is kept", () => {
  const made = film((data) => { Object.assign(data, { style: "noir", script: "alert(1)" }); Object.assign(data.shots[0], { url: "https://example.com/a.js", cut: "spin" }); });
  assert.deepEqual([made.style, made.sketch, made.twos, made.music], ["anime", false, true, null]);
  assert.deepEqual([made.shots[0].cut, made.shots[0].camera.zoom, made.shots[0].light, made.shots[0].title], ["cut", [[0, 35]], [[0, 1]], "one"]);
  assert.ok(!JSON.stringify(made).includes("alert") && !JSON.stringify(made).includes("example.com"));
  const parsed = parseWidget(envelope("film", raw()));
  assert.ok([widgetText(parsed.widget)].flat().join("\n").includes("Mia: Hello, little bird!"));
});

test("a film finds its cast among the conversation's model cards, at their newest version", () => {
  const ball = { parts: [{ shape: "sphere", radius: 1 }] };
  const post = (id, version, type, data) => "```widget\n" + envelope(type, data, { widget_id: id, version }) + "\n```";
  const said = (text, n) => ({ id: `m${n}`, sender: "claude", kind: "message", text, ts: n });
  const index = indexWidgets([
    said(post("mia-model", 1, "model", ball), 1), said(post("mia-model", 2, "model", { ...ball, note: "taller" }), 2),
    said(post("bird-model", 1, "stats", { items: [{ label: "Birds", value: 1 }] }), 3),
  ]);
  const [mia, bird, beach] = filmCast(film(), index);
  assert.ok(mia.source.includes("taller") && mia.reason === "");
  assert.match(bird.reason, /is not a 3D model/);
  assert.match(beach.reason, /No card named `beach-model`/);
});

test("an AI is told of the film's words and limits as the check has them", () => {
  const source = read("../src-tauri/src/prompt.rs");
  const start = source.indexOf("pub(crate) const FILM_GUIDANCE"), opens = source.indexOf('"', start) + 1;
  const guidance = source.slice(opens, opens + source.slice(opens).search(/(?<!\\)";/)).replace(/\\\r?\n\s*/g, "").replaceAll('\\"', '"').replaceAll("\\n", "\n");
  for (const words of [FILM_CUTS, FILM_EFFECTS, FILM_WORDS]) assert.ok(guidance.includes(words.join("|")), words[0]);
  for (const mood of FACE_MOODS) assert.ok(guidance.includes(mood), mood);
  assert.ok(guidance.includes("Up to 12 in the cast, 40 shots of 0.3 to 30 seconds and 180 seconds in all; per shot 8 actors, 16 acts each, 8 lines, 8 effects and 16 sounds"));
  assert.ok(guidance.length < 3400, `the guide stays short: ${guidance.length} characters`);
  const document = read("../docs/GENERATIVE_WIDGETS.md").replace(/\s+/g, " ");
  for (const word of [...FILM_CUTS, ...FILM_EFFECTS, ...FILM_WORDS, ...FACE_MOODS]) assert.ok(document.includes(`\`${word}\``), word);
  for (const said of ["Up to 12 members", "Up to 40, each 0.3 to 30 `seconds` long, and 180 seconds in all"]) assert.ok(document.includes(said), said);
});

test("the film card plays, exports and gives way like the model card", () => {
  const card = read("../src/WidgetCard.tsx"), view = read("../src/WidgetFilm.tsx");
  assert.match(card, /<WidgetFilm data=\{widget\.data\} members=\{filmCast\(widget\.data, index\)\} exports=\{film\} \/>/);
  assert.match(view, /return encodeVideo\(\{[\s\S]*sound: \(context, level\) => scheduleFilm\(context, level, data, 0\)/, "a film is saved as one video with its sound");
  for (const label of ["Storyboard", "Sketch", "Words", "Sound"]) assert.ok(view.includes(`>${label}</button>`), label);
  for (const name of ["WidgetFilm.tsx", "film-stage.ts", "film-overlay.ts", "anime-face.ts", "model-build.ts"]) assert.doesNotMatch(read(`../src/${name}`), /\beval\(|new Function|innerHTML|fetch\(|https?:\/\//, name);
});
