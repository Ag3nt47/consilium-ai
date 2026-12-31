// The hand-drawn cards: what a sheet of drawings and an anime card may hold, which sheets a film
// is played from, and which recording belongs to which line.
import assert from "node:assert/strict";
import test from "node:test";
import { filmLines, loudness, matchVoices, spoken } from "../src/anime-sound.mjs";
import { flatten, inkArea } from "../src/cel-draw.mjs";
import { poseAt, speechAt } from "../src/cel-film.mjs";
import { animeSheets, indexWidgets, parseWidget, widgetText } from "../src/genui.mjs";

const envelope = (id, type, data, version = 1) => JSON.stringify({ widget_id: id, type, version, title: id, lifecycle_state: "ready", source_run_id: "t", data });
const LINE = "M0 0L10 0";
const art = (change = () => {}) => {
  const data = {
    palette: { skin: "#fbe0cd", ink: "#2a2140", sky: { from: [0, 0], to: [0, 1], stops: [[0, "#101a4a"], [1, "#4a2f6b", 0.5]] } },
    drawings: [{ id: "bust", parts: [
      { id: "head", shapes: [{ d: "M0 0C0 10 10 10 10 0Z", fill: "skin", ink: "ink", inside: [{ d: LINE, ink: "ink" }] }, { soft: { x: 1, y: 2, rx: 3, ry: 4 }, fill: "skin" }] },
      { id: "mouth", parent: "head", cels: { shut: [{ d: LINE, ink: "ink" }], small: [], wide: [] } },
    ] }],
  };
  change(data);
  return data;
};
const film = (change = () => {}) => {
  const data = {
    sheets: [{ id: "mia", widget: "mia-art" }],
    shots: [
      { id: "one", seconds: 2, layers: [{ id: "mia", sheet: "mia", drawing: "bust", keys: [[0, 960, 540]], cels: [[1, "mouth", "wide"]], talk: { part: "mouth", cels: ["shut", "small", "wide"] } }], say: [{ id: "m01", at: 0.5, seconds: 1, by: "mia", text: "こんばんは。", subtitle: "Good evening." }] },
      { id: "two", seconds: 3, say: [{ id: "m02", at: 1, seconds: 1, text: "Hm." }], sounds: [{ at: 1, sound: "chime" }] },
    ],
    sounds: [{ id: "chime", layers: [{ wave: "sine", from: 880, length: 0.5 }] }],
  };
  change(data);
  return data;
};
const good = (type, data) => { const parsed = parseWidget(envelope("x", type, data)); assert.ok(parsed.ok, parsed.error); return parsed.widget; };
const refused = (type, data, why) => { const parsed = parseWidget(envelope("x", type, data)); assert.equal(parsed.ok, false, why.source); assert.match(parsed.error, why); };

test("a sheet of drawings is checked and every shape is written out in full", () => {
  const { drawings, palette } = good("drawings", art()).data, [head, mouth] = drawings[0].parts;
  assert.deepEqual([head.shapes[0].width, head.shapes[0].alpha, head.shapes[0].inside[0].taper], [5, 1, 0]);
  assert.equal(mouth.shows, "shut");
  assert.deepEqual(drawings[0].origin, [960, 540]);
  assert.equal(palette.sky.stops[1][2], 0.5);
});

test("a path can draw and do nothing else, and a colour is one of the palette's", () => {
  for (const d of ["url(#x)", "M0 0A5 5 0 0 1 9 9", "m0 0l9 9", "", "M0 0<script>", 7, "M", "M0 0L1.2.3 4", "M0 0L5", "M0 0C1 2 3 4 5", "M0 0L--1 2", "M0 0L1,,2 3", "M0 0Z4", "M0 0L99999999 1"]) refused("drawings", art((data) => { data.drawings[0].parts[0].shapes[0].d = d; }), /needs a path/);
  refused("drawings", art((data) => { data.drawings[0].parts[0].shapes[0].inside[0].d = "javascript:1"; }), /needs a path/);
  for (const fill of ["hair", "constructor", "__proto__", "url(x)"]) refused("drawings", art((data) => { data.drawings[0].parts[0].shapes[0].fill = fill; }), /not in the palette/);
  refused("drawings", art((data) => { data.palette.skin = "expression(1)"; }), /palette's "skin"/);
  refused("drawings", art((data) => { data.drawings[0].parts[0].parent = "mouth"; }), /does not come before it/);
  refused("drawings", art((data) => { data.drawings[0].parts[1].shows = "grin"; }), /cel it does not have/);
  refused("drawings", art((data) => { data.drawings[0].parts[0].shapes = Array.from({ length: 261 }, () => ({ d: LINE, ink: "ink" })); }), /at most 260 shapes/);
});

test("an anime card's times, names and limits are held", () => {
  const made = good("anime", film());
  assert.equal(made.data.seconds, 5);
  assert.deepEqual(made.data.shots[0].layers[0].keys, [[0, 960, 540, 1, 0, 1, 1]]);
  assert.ok(widgetText(made).some((line) => line.includes("こんばんは。 (Good evening.)")));
  refused("anime", film((data) => { data.shots[1].say[0].id = "m01"; }), /its own `id`/);
  refused("anime", film((data) => { data.shots[0].layers[0].sheet = "goro"; }), /needs a `sheet` of this film/);
  refused("anime", film((data) => { data.shots[0].layers[0].keys = [[1, 0, 0], [0, 0, 0]]; }), /needs `keys`/);
  refused("anime", film((data) => { data.shots[1].sounds[0].at = 9; }), /outside the shot/);
  refused("anime", film((data) => { data.music = [{ song: "none", from: 0, to: 2 }]; }), /needs a `song`/);
  refused("anime", film((data) => { data.shots = Array.from({ length: 6 }, (_, index) => ({ id: `s${index}`, seconds: 60 })); }), /at most 300 seconds/);
});

test("a film is played from the newest cards of drawings, and says which one is not there", () => {
  const said = (id, text) => ({ id, seq: 1, ts: 1, conversation: "c", sender: "claude", kind: "message", text });
  const box = (text) => `\`\`\`widget\n${text}\n\`\`\``;
  const { data } = good("anime", film((each) => { each.sheets.push({ id: "town", widget: "town-art" }, { id: "poll", widget: "votes" }); }));
  const index = indexWidgets([said("a", box(envelope("mia-art", "drawings", art()))), said("b", box(envelope("mia-art", "drawings", art((each) => { each.note = "Newer."; }), 2))), said("c", box(envelope("votes", "poll", { question: "Which?", options: [{ id: "a", label: "A" }, { id: "b", label: "B" }] })))]);
  const [mia, town, votes] = animeSheets(data, index);
  assert.match(mia.source, /Newer\./);
  assert.match(town.reason, /No card named `town-art`/);
  assert.match(votes.reason, /not a card of drawings/);
});

test("recordings are matched by name, lead the mouth and make the music step back", () => {
  const { data } = good("anime", film()), lines = filmLines(data);
  assert.deepEqual(lines.map((line) => [line.id, line.start]), [["m01", 0.5], ["m02", 3]]);
  const { files, unknown } = matchVoices(["M01.WAV", "holiday.mp3", "m02.take2.wav", "m02.ogg"], lines);
  assert.deepEqual([...files], [["m01", 0], ["m02", 3]]);
  assert.deepEqual(unknown, ["holiday.mp3", "m02.take2.wav"]);
  const loud = loudness(Float32Array.from({ length: 3000 }, (_, index) => (index < 1500 ? 0 : 0.5)), 1500);
  assert.deepEqual([loud.length, loud[0], loud[59]], [60, 0, 1]);
  const voices = new Map([["m01", { seconds: 1, loud: [0, 0.3, 1] }], ["m02", { seconds: 1, loud: [1] }]]);
  assert.deepEqual(spoken(lines, voices), [[0.5, 1.5], [3, 4]]);
  const [shot] = data.shots, mouth = (at) => poseAt(shot.layers[0], 0, speechAt(shot, at, voices)).cels.mouth;
  assert.deepEqual([mouth(0.5), mouth(0.54), mouth(0.57), mouth(1.9)], ["shut", "small", "wide", undefined]);
});

test("a line of ink covers its path and thins towards its ends", () => {
  assert.ok(flatten("M0 0C0 50 100 50 100 0").length > 0);
  const across = (outline, at) => { const ys = [...outline.matchAll(/(-?[\d.]+)[ ,](-?[\d.]+)/g)].map(([, x, y]) => [Number(x), Number(y)]).filter(([x]) => Math.abs(x - at) < 6).map(([, y]) => y); return Math.max(...ys) - Math.min(...ys); };
  const line = inkArea("M0 0L200 0", 20, 1);
  assert.ok(across(line, 100) > across(line, 8), "thicker in the middle than near the end");
});
