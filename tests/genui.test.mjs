import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import test from "node:test";
import {
  ACTION_PREFIX, CHANGE_ACTION, CORE_WIDGET_TYPES, DASHBOARD_HEIGHTS, WIDGET_TYPES, actionEvent, actionLine, chartCsv, closedFences, createActionRouter, dashboardCells, indexWidgets,
  applyWidgetEdit, editKey, isWidgetEditLanguage, isWidgetLanguage, noteNumber, parseWidget, readActionLine, readWidgetEdit, widgetFallback, widgetText,
  tableCsv,
} from "../src/genui.mjs";
import { PREVIEW_SCHEMES, nextPreviewScheme, previewColorScheme, readPreviewScheme } from "../src/preview-scheme.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const envelope = (type, data, more = {}) => JSON.stringify({
  widget_id: "w1", type, version: 1, title: "A widget", lifecycle_state: "ready", source_run_id: "task-1", data, ...more,
});
const widget = (type, data, more) => {
  const parsed = parseWidget(envelope(type, data, more));
  assert.ok(parsed.ok, parsed.error);
  return parsed.widget;
};
/** The payload is refused with a sentence, which says `why` when that is given. */
const refused = (type, data, why) => {
  const parsed = parseWidget(envelope(type, data));
  assert.equal(parsed.ok, false, `${type} ${JSON.stringify(data).slice(0, 60)}`);
  assert.ok(parsed.error.length > 10);
  if (why) assert.match(parsed.error, why);
};
const fence = (source) => "```widget\n" + source + "\n```";
const message = (id, sender, text, ts = 1) => ({ id, sender, kind: "message", text, ts });

const GOOD = {
  chart: { kind: "line", unit: "ms", series: [{ name: "p50", points: [[1, 20], [2, 24], [3, 19]] }] },
  diff: { subject: "README.md", changes: [{ id: "c1", heading: "Intro", before: "old line", after: "new line" }] },
  approval: { action: "Delete the build folder", risk: "high", command: "Remove-Item build -Recurse", rollback: "Rebuild takes 8 minutes" },
  tree: { nodes: [{ id: "root", label: "Release" }, { id: "a", parent: "root", label: "Build", owner: "Claude", status: "running" }] },
  diagram: { code: "graph TD; A-->B" },
  model: { units: "mm", parts: [{ name: "Tire", shape: "lathe", profile: [[2, 0], [3, 0.5], [3, 1.5], [2, 2]], color: "#222222" }, { shape: "box", size: [1, 2, 3], position: [0, 1, 0], rotation: [0, 45, 0] }] },
  map: { latitude: 27.8, longitude: -81.7, zoom: 6, label: "Florida" },
  table: { columns: ["Endpoint", "p95 ms"], rows: [["/thumb", 61], ["/render", 480]] },
  kanban: { columns: [{ id: "todo", title: "To do", cards: [{ id: "c1", title: "Fix the cache key", owner: "Claude" }] }, { id: "done", title: "Done", cards: [] }] },
  timeline: { items: [{ id: "a", label: "Build", start: "2026-12-01", end: "2026-12-05", status: "running" }, { id: "b", label: "Ship", start: "2026-12-08", milestone: true }] },
  matrix: { columns: ["Windows", "Mac"], rows: [{ label: "Rust core", cells: ["pass", { state: "fail", text: "2" }] }] },
  stats: { items: [{ label: "CPU", value: 42, unit: "%", percent: 42, state: "ok" }, { label: "Failures", value: 3 }] },
  poll: { question: "Which store?", options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }] },
  form: { fields: [{ id: "width", label: "Width (mm)", kind: "number", value: 205, required: true }, { id: "rim", label: "Rim", kind: "select", options: ["15", "16"] }] },
  steps: { steps: [{ id: "a", title: "Install", state: "done", command: "npm ci" }, { id: "b", title: "Build", state: "failed", output: "error TS2339" }] },
  dashboard: { columns: 2, note: "The last hour.", items: [{ widget: "latency", span: 2 }, { widget: "errors" }, { widget: "todo", height: "tall" }] },
  film: { cast: [{ id: "mia", widget: "mia" }], shots: [{ id: "s1", seconds: 2, actors: [{ who: "mia" }], camera: { from: [0, 1, 3], to: [0, 1, 0] }, say: [{ at: 0.5, who: "mia", text: "Hello." }] }] },
  drawings: { palette: { ink: "#2a2140" }, drawings: [{ id: "dot", parts: [{ id: "all", shapes: [{ d: "M0 0L9 0L9 9Z", fill: "ink" }] }] }] },
  anime: { sheets: [{ id: "mia", widget: "mia" }], shots: [{ id: "s1", seconds: 2, layers: [{ id: "mia", sheet: "mia", drawing: "dot", keys: [[0, 960, 540]] }], say: [{ id: "m01", at: 0.5, text: "Hello." }] }] },
};

test("every registered type draws from a good payload and says itself in text", () => {
  assert.deepEqual(Object.keys(GOOD).sort(), Object.keys(CORE_WIDGET_TYPES).sort());
  for (const [type, data] of Object.entries(GOOD)) {
    const made = widget(type, data);
    assert.equal(made.type, type);
    assert.ok(widgetText(made).length > 0, type);
  }
  assert.ok(isWidgetLanguage("widget") && isWidgetLanguage("GenUI") && !isWidgetLanguage("material") && !isWidgetLanguage("powershell"));
});

test("the envelope must carry every field the protocol names", () => {
  for (const field of ["widget_id", "type", "version", "title", "lifecycle_state", "source_run_id", "data"]) {
    const raw = JSON.parse(envelope("chart", GOOD.chart));
    delete raw[field];
    const parsed = parseWidget(JSON.stringify(raw));
    assert.equal(parsed.ok, false, field);
    assert.match(parsed.error, new RegExp(field === "type" ? "type" : field), field);
  }
  assert.equal(parseWidget(envelope("chart", GOOD.chart, { version: 0 })).ok, false);
  assert.equal(parseWidget(envelope("chart", GOOD.chart, { version: 1.5 })).ok, false);
  assert.equal(parseWidget(envelope("chart", GOOD.chart, { widget_id: "has space" })).ok, false);
  assert.equal(parseWidget(envelope("hologram", {})).ok, false);
  assert.equal(parseWidget(envelope("chart", GOOD.chart, { lifecycle_state: "done" })).ok, false);
  assert.equal(parseWidget(envelope("chart", GOOD.chart, { theme_override: "neon" })).ok, false);
  assert.equal(widget("chart", GOOD.chart, { theme_override: "light" }).theme, "light");
});

test("a malformed payload falls back to text and never throws", () => {
  const broken = [
    "", "   ", "not json", "[1,2,3]", "null", "42", '{"widget_id":', "{}",
    envelope("chart", { kind: "pie", series: [] }),
    envelope("chart", { kind: "line", series: [{ name: "a", points: [["x", 1]] }] }),
    envelope("chart", { kind: "bar", series: [{ name: "a", values: [1, 2] }] }),
    envelope("chart", { kind: "bar", categories: ["a", "b"], series: [{ name: "a", values: [1] }] }),
    envelope("chart", { kind: "line", series: Array.from({ length: 9 }, (_, index) => ({ name: `s${index}`, points: [[0, 1]] })) }),
    envelope("diff", { changes: [{ id: "c1" }] }),
    envelope("diff", { changes: [{ id: "c1", after: "x" }, { id: "c1", after: "y" }] }),
    envelope("approval", { action: "Do it", risk: "extreme" }),
    envelope("approval", { risk: "low" }),
    envelope("tree", { nodes: [{ id: "a", label: "A", parent: "missing" }] }),
    envelope("tree", { nodes: [{ id: "a", label: "A", parent: "b" }, { id: "b", label: "B", parent: "a" }] }),
    envelope("diagram", { language: "graphviz", code: "digraph {}" }),
    envelope("diagram", { code: "   " }),
    envelope("chart", "a string"),
    envelope("chart", { kind: "line", series: [{ name: "a", points: "x".repeat(200_000) }] }),
  ];
  for (const source of broken) {
    const parsed = parseWidget(source);
    assert.equal(parsed.ok, false, source.slice(0, 80));
    assert.ok(parsed.error.length > 0);
    const fallback = widgetFallback(source, parsed.error);
    assert.equal(typeof fallback.title, "string");
    assert.ok(Array.isArray(fallback.lines) && fallback.lines.every((line) => typeof line === "string"));
  }
  // What can still be read is kept: the title, and good data under a bad envelope as its type says it.
  const kept = widgetFallback(envelope("approval", GOOD.approval, { version: "two" }), "bad version");
  assert.equal(kept.title, "A widget");
  assert.ok(kept.lines.includes("Asks to: Delete the build folder") && kept.lines.includes("Risk: high"));
});

test("loading and error widgets need no finished data", () => {
  const loading = parseWidget(envelope("chart", {}, { lifecycle_state: "loading" }));
  assert.ok(loading.ok && loading.widget.data === null);
  const failed = parseWidget(envelope("chart", { message: "The query timed out." }, { lifecycle_state: "error" }));
  assert.ok(failed.ok && failed.widget.message === "The query timed out.");
  assert.equal(parseWidget(envelope("chart", {}, { lifecycle_state: "partial" })).ok, false, "a partial widget still has to be drawable");
});

test("a category chart keeps gaps and exports its numbers as CSV", () => {
  const made = widget("chart", { kind: "bar", x_label: "Day", categories: ["Mon", "Tue, late"], series: [{ name: "Builds", values: [3, null] }, { name: 'Fail "hard"', values: [1, 2] }] });
  assert.deepEqual(made.data.series[0].points, [{ x: 0, y: 3 }, { x: 1, y: null }]);
  assert.equal(chartCsv(made.data), 'Day,Builds,"Fail ""hard"""\nMon,3,1\n"Tue, late",,2\n');
  const line = widget("chart", { kind: "line", series: [{ name: "a", points: [[2, 5], [1, 4]] }, { name: "b", points: [[2, 7]] }] });
  assert.equal(chartCsv(line.data), "x,a,b\n1,4,\n2,5,7\n");
});

test("an action is typed, names its widget and version, and reads back from its line", () => {
  const gate = widget("approval", GOOD.approval);
  assert.equal(actionEvent(gate, "delete_everything"), null, "a type sends only the actions it lists");
  assert.equal(actionEvent(widget("chart", GOOD.chart), "approve_once"), null);
  const event = actionEvent(gate, "approve_once");
  assert.deepEqual({ ...event, key: undefined }, { widget_id: "w1", version: 1, action: "approve_once", payload: {}, key: undefined });
  const line = actionLine(event);
  assert.ok(line.startsWith(`${ACTION_PREFIX} {`) && !line.includes("\n"));
  assert.deepEqual(readActionLine(`Sure.\n${line}`), event);
  // The same payload is the same action whatever order its keys were written in.
  const tree = widget("tree", GOOD.tree);
  assert.equal(actionEvent(tree, "retry_task", { node: "a", why: "flaky" }).key, actionEvent(tree, "retry_task", { why: "flaky", node: "a" }).key);
  assert.equal(readActionLine("WIDGET-ACTION: not json"), null);
  assert.equal(readActionLine("no action here"), null);
});

test("the index is rebuilt from the chat: newest version per widget, and what was already sent", () => {
  const v1 = fence(envelope("approval", GOOD.approval));
  const v2 = fence(envelope("approval", GOOD.approval, { version: 2 }));
  const sent = actionLine(actionEvent(widget("approval", GOOD.approval), "reject"));
  const index = indexWidgets([
    message("e1", "claude", `Please decide.\n${v1}`),
    message("e2", "human", sent, 50),
    message("e3", "claude", v2),
    message("e4", "gpt", fence("not a widget at all")),
    message("e5", "claude", "WIDGET-ACTION: {\"widget_id\":\"w1\",\"version\":2,\"action\":\"approve_once\"}"),
  ]);
  assert.deepEqual(index.latest.get("w1"), { version: 2, sender: "claude", eventId: "e3" });
  assert.equal(index.sent.get("w1@1").length, 1);
  assert.equal(index.sent.get("w1@1")[0].at, 50);
  assert.equal(index.sent.has("w1@2"), false, "only the person's own messages count as actions");
});

test("what a command printed, and what a person quotes, is not their answer on a card", () => {
  const line = actionLine(actionEvent(widget("approval", GOOD.approval), "approve_once"));
  const card = message("e1", "claude", fence(envelope("approval", GOOD.approval)));
  for (const text of [
    `Ran command from Claude's message (exit code 0, 0.1 s):\n\`\`\`text\n${line}\n\`\`\`\n(command ref e1#0)`,
    `Ran command from Claude's message (exit code 0, 0.1 s):\n${line}\n(command ref e1#0)`,
    `> ${line}\nWhat is this?`,
    `> ${line}`,
    `What does ${line} mean?`,
    `Is this right?\n${line}`,
  ]) assert.equal(indexWidgets([card, message("e2", "human", text)]).sent.size, 0, text);
  assert.equal(indexWidgets([card, message("e2", "human", `${line}\n`)]).sent.get("w1@1").length, 1);
});

test("the router sends an action once, and never for a widget that has been replaced or answered", async () => {
  const delivered = [];
  let index = { latest: new Map([["w1", { version: 1, sender: "claude", eventId: "e1" }]]), sent: new Map() };
  const router = createActionRouter({ index: () => index, deliver: (event) => { delivered.push(event.action); } });
  const gate = widget("approval", GOOD.approval);

  assert.deepEqual(await router.dispatch(gate, "launch_missiles"), { ok: false, reason: "unknown-action" });
  assert.deepEqual(await router.dispatch(gate, "approve_once"), { ok: true });
  assert.deepEqual(await router.dispatch(gate, "approve_once"), { ok: true, repeated: true }, "a double click sends nothing more");
  assert.deepEqual(await router.dispatch(gate, "reject"), { ok: false, reason: "answered" }, "one answer per version");
  assert.deepEqual(delivered, ["approve_once"]);

  // After a restart the router is new, but the chat still says what was sent.
  index = { ...index, sent: new Map([["w1@1", [{ ...actionEvent(gate, "approve_once"), at: 5 }]]]) };
  const restarted = createActionRouter({ index: () => index, deliver: (event) => { delivered.push(event.action); } });
  assert.deepEqual(await restarted.dispatch(gate, "approve_once"), { ok: true, repeated: true });
  assert.deepEqual(await restarted.dispatch(gate, "approve_session"), { ok: false, reason: "answered" });

  index = { latest: new Map([["w1", { version: 2, sender: "claude", eventId: "e3" }]]), sent: new Map() };
  assert.deepEqual(await restarted.dispatch(gate, "approve_once"), { ok: false, reason: "superseded" });
  assert.deepEqual(await restarted.dispatch(widget("approval", GOOD.approval, { lifecycle_state: "stale" }), "approve_once"), { ok: false, reason: "not-ready" });
  assert.deepEqual(delivered, ["approve_once"]);
});

test("an action that could not be delivered may be tried again, and tree actions repeat per node", async () => {
  let fail = true;
  const delivered = [];
  const index = { latest: new Map(), sent: new Map() };
  const router = createActionRouter({ index: () => index, deliver: async (event) => { if (fail) throw new Error("offline"); delivered.push(`${event.action}:${event.payload.node ?? ""}`); } });
  const gate = widget("approval", GOOD.approval);
  assert.deepEqual(await router.dispatch(gate, "reject"), { ok: false, reason: "failed" });
  fail = false;
  assert.deepEqual(await router.dispatch(gate, "reject"), { ok: true });
  const tree = widget("tree", GOOD.tree, { widget_id: "t1" });
  assert.deepEqual(await router.dispatch(tree, "pause_task", { node: "a" }), { ok: true });
  assert.deepEqual(await router.dispatch(tree, "pause_task", { node: "root" }), { ok: true });
  assert.deepEqual(await router.dispatch(tree, "pause_task", { node: "a" }), { ok: true, repeated: true });
  assert.deepEqual(delivered, ["reject:", "pause_task:a", "pause_task:root"]);
});

test("each new type refuses data it cannot draw, with a sentence that says why", () => {
  refused("model", { parts: [] });
  refused("model", { parts: [{ shape: "teapot" }] });
  refused("model", { parts: [{ shape: "box", size: [1, 0, 3] }] });
  refused("model", { parts: [{ shape: "lathe", profile: [[1, 0]] }] });
  refused("model", { parts: Array.from({ length: 401 }, () => ({ shape: "sphere", radius: 1 })) }, /at most 400 parts/);
  assert.equal(widget("model", { parts: Array.from({ length: 400 }, () => ({ shape: "sphere", radius: 1 })) }).data.parts.length, 400);
  refused("map", { latitude: 127.8, longitude: -81.7 });
  refused("map", { latitude: "27.8", longitude: -81.7 });
  refused("table", { columns: ["a", "b"], rows: [[1]] });
  refused("table", { columns: [], rows: [] });
  refused("kanban", { columns: [{ id: "todo", title: "To do", cards: [{ id: "c1", title: "A" }, { id: "c1", title: "B" }] }] });
  refused("timeline", { items: [{ id: "a", label: "Build", start: "2026-12-05", end: "2026-12-01" }] });
  refused("timeline", { items: [{ id: "a", label: "Build", start: "next week" }] });
  refused("matrix", { columns: ["Windows"], rows: [{ label: "Rust", cells: ["green"] }] });
  refused("stats", { items: [{ label: "CPU", value: 42, percent: 140 }] });
  refused("poll", { question: "Which?", options: [] });
  refused("form", { fields: [{ id: "size", label: "Size", kind: "select", options: ["only one"] }] });
  refused("steps", { steps: [{ id: "a" }] });
  const painted = parseWidget(envelope("model", { parts: [{ shape: "box", size: [1, 2, 3], color: "red; background: url(x)" }, { shape: "sphere", radius: 1, color: "#AABBCC" }] })).widget.data.parts;
  assert.deepEqual(painted.map((part) => part.color), ["", "#aabbcc"], "a colour is six hex digits or it is dropped");
});

test("a form never asks for a secret, and what it sends is a typed action", async () => {
  for (const field of [{ id: "pw", label: "Your password" }, { id: "key", label: "API key" }, { id: "token", label: "Anything" }, { id: "x", label: "GitHub token" }]) {
    assert.equal(parseWidget(envelope("form", { fields: [field] })).ok, false, field.label);
  }
  const kinds = read("../src/WidgetKinds.tsx");
  assert.doesNotMatch(kinds, /type="password"/);
  assert.match(kinds, /Do not enter passwords or keys\./);
  const widget = parseWidget(envelope("form", GOOD.form, { widget_id: "size" })).widget;
  const delivered = [];
  let index = { latest: new Map(), sent: new Map() };
  const router = createActionRouter({ index: () => index, deliver: async (action) => { delivered.push(actionLine(action)); } });
  assert.deepEqual(await router.dispatch(widget, "submit", { values: { width: 215, rim: "16" } }), { ok: true });
  const got = readActionLine(delivered[0]);
  assert.deepEqual([got.widget_id, got.version, got.action, got.payload], ["size", 1, "submit", { values: { width: 215, rim: "16" } }]);
  index = indexWidgets([message(1, "claude", "```widget\n" + envelope("form", GOOD.form, { widget_id: "size" }) + "\n```"), message(2, "human", delivered[0])]);
  assert.equal((await router.dispatch(widget, "submit", { values: {} })).reason, "answered", "a form is sent once");
  assert.equal((await router.dispatch(widget, "move_card", {})).reason, "unknown-action");
});

test("any card can be asked to change, in words, and any AI may post the next version", async () => {
  const model = parseWidget(envelope("model", GOOD.model, { widget_id: "world" })).widget;
  assert.equal(actionEvent(model, CHANGE_ACTION, { text: "   " }), null, "an empty request is not sent");
  assert.deepEqual(actionEvent(model, CHANGE_ACTION, { text: "add a river", extra: "dropped" }).payload, { text: "add a river" });
  const fence = (version, sender, id) => message(id, sender, "```widget\n" + envelope("model", GOOD.model, { widget_id: "world", version }) + "\n```");
  const index = indexWidgets([fence(1, "claude", 1), fence(2, "gemini", 2)]);
  assert.equal(index.latest.get("world").version, 2, "another AI's higher version replaces the card");
  const app = read("../src/App.tsx");
  assert.match(app, /event\.action === CHANGE_ACTION\s+\? \{ action: event, to: composerTargets\(\)\.to \}\s+: await widgetReply\(/, "a change request goes to the AIs being asked, not only the card's author");
  assert.match(read("../src/WidgetCard.tsx"), /\{staged && !locked && <ChangeBox/);
});

test("a model is built from measured parts and a map from two numbers", () => {
  const model = read("../src/WidgetModel.tsx");
  assert.doesNotMatch(model, /Loader\b|fetch\(|\.load\(/, "a model card loads no file and no address");
  assert.match(model, /STLExporter/);
  const map = read("../src/WidgetMap.tsx");
  assert.match(map, /src=\{workspaceMapEmbedUrl\(data\)\}/, "the map's address is built from the checked latitude and longitude only");
  assert.match(map, /sandbox="allow-scripts allow-same-origin"/);
  assert.match(map, /referrerPolicy="no-referrer"/);
  assert.equal(tableCsv(parseWidget(envelope("table", { columns: ["a", "b"], rows: [["x,y", 2]] })).widget.data), 'a,b\n"x,y",2\n');
});

// ---------------------------------------------------------------------------------------------
// The model: parts that hang from each other, surfaces, a world, animations, sounds and music.

const BALL = { shape: "sphere", radius: 1 };
const model = (data) => widget("model", data).data;
/** A leg of two parts, a sound and a clip that bends the knee: every new kind of field once. */
const WALKER = {
  parts: [
    { id: "thigh", name: "Thigh", shape: "capsule", radius: 0.2, height: 1, position: [0, 2, 0], offset: [0, -0.5, 0] },
    { id: "shin", parent: "thigh", name: "Shin", shape: "capsule", radius: 0.15, height: 1, position: [0, -1, 0], offset: [0, -0.5, 0] },
  ],
  sounds: [{ id: "step", layers: [{ wave: "noise", from: 300, to: 80, length: 0.2 }] }],
  animations: [{ id: "walk", duration: 1, tracks: [{ part: "shin", rotation: [[0, 0, 0, 0], [0.5, 40, 0, 0], [1, 0, 0, 0]] }], events: [{ at: 0.5, sound: "step" }] }],
  music: { tempo: 100, tracks: [{ wave: "square", notes: [[0, "E2", 1]] }] },
};
const walker = (change) => { const data = structuredClone(WALKER); change(data); return data; };

test("a model with none of the new fields reads as it always did", () => {
  const made = model({
    units: "mm", note: "A wheel",
    parts: [
      { name: "Tire", shape: "lathe", profile: [[2, 0], [3, 0.5], [3, 1.5], [2, 2]], color: "#222222" },
      { shape: "box", size: [1, 2, 3], position: [0, 1, 0], rotation: [0, 45, 0] },
      { shape: "cylinder", radius: 1, height: 2, radius_top: 0.5, color: "#AABBCC" },
      { shape: "extrude", outline: [[0, 0], [1, 0], [0, 1]], depth: 0.2 },
    ],
  });
  // Exactly what the same payload gave before a part could have a parent, a pattern or a sound.
  const before = [
    { name: "Tire", shape: "lathe", profile: [[2, 0], [3, 0.5], [3, 1.5], [2, 2]], position: [0, 0, 0], rotation: [0, 0, 0], color: "#222222" },
    { name: "Part 2", shape: "box", size: [1, 2, 3], position: [0, 1, 0], rotation: [0, 45, 0], color: "" },
    { name: "Part 3", shape: "cylinder", radius: 1, radiusTop: 0.5, height: 2, position: [0, 0, 0], rotation: [0, 0, 0], color: "#aabbcc" },
    { name: "Part 4", shape: "extrude", outline: [[0, 0], [1, 0], [0, 1]], depth: 0.2, position: [0, 0, 0], rotation: [0, 0, 0], color: "" },
  ];
  assert.equal(made.units, "mm");
  assert.equal(made.note, "A wheel");
  assert.deepEqual(made.parts.map((part, index) => Object.fromEntries(Object.keys(before[index]).map((key) => [key, part[key]]))), before);
  assert.deepEqual(widgetText(widget("model", GOOD.model)), ["Tire: lathe at 0, 0, 0 mm", "Part 2: box at 0, 1, 0 mm"]);
});

test("what a model leaves out has a plain default", () => {
  for (const pattern of ["stripes", "spots", "scales", "checker", "hide", "noise"]) assert.equal(model({ parts: [{ ...BALL, pattern }] }).parts[0].pattern, pattern);
  const made = model({ parts: [BALL, { ...BALL, scenery: "yes", pattern: "plaid", scale: [2, 1, 0.5] }] });
  assert.deepEqual(
    { ...made, parts: undefined },
    { units: "", note: "", parts: undefined, detail: "high", shading: "smooth", ground: false, style: "realistic", scene: null, camera: null, animations: [], sounds: [], music: null },
  );
  assert.deepEqual(made.parts[0], {
    id: "part-1", name: "Part 1", parent: null, scenery: false, shape: "sphere", radius: 1, position: [0, 0, 0], rotation: [0, 0, 0], offset: [0, 0, 0], scale: [1, 1, 1],
    color: "", color2: "", pattern: "none", patternScale: 4, roughness: 0.6, metalness: 0.08, glow: false, opacity: 1, face: null,
  });
  assert.deepEqual([made.parts[1].id, made.parts[1].scenery, made.parts[1].pattern, made.parts[1].scale], ["part-2", false, "none", [2, 1, 0.5]], "scenery is true or it is false; an unknown pattern is none");

  const set = model({ detail: "low", shading: "flat", ground: true, style: "cartoon", parts: [{ ...BALL, scenery: true, pattern: "scales", pattern_scale: 900, roughness: 7, metalness: -1 }] });
  assert.deepEqual([set.detail, set.shading, set.ground, set.style], ["low", "flat", true, "cartoon"]);
  assert.deepEqual([set.parts[0].scenery, set.parts[0].pattern, set.parts[0].patternScale, set.parts[0].roughness, set.parts[0].metalness], [true, "scales", 50, 1, 0], "a number out of range is brought to the nearest end");
  const odd = model({ detail: "ultra", shading: "phong", ground: "yes", style: "oil", parts: [BALL] });
  assert.deepEqual([odd.detail, odd.shading, odd.ground, odd.style], ["high", "smooth", false, "realistic"]);
  refused("model", { parts: [{ ...BALL, scale: [1, 0, 1] }] }, /scale as three numbers from 0\.01 to 100/);
  refused("model", { parts: [{ ...BALL, offset: [1, 2] }] }, /position, rotation and offset as three numbers each/);
});

test("a part hangs from another by its id, and never from itself", () => {
  const made = model(WALKER);
  assert.deepEqual(made.parts.map((part) => [part.id, part.parent, part.offset]), [["thigh", null, [0, -0.5, 0]], ["shin", "thigh", [0, -0.5, 0]]]);
  assert.ok(widgetText(widget("model", WALKER)).includes("Shin: capsule at 0, -1, 0 (on thigh)"));
  // A parent may be written after its child.
  assert.equal(model({ parts: [{ ...BALL, id: "hand", parent: "arm" }, { ...BALL, id: "arm" }] }).parts[0].parent, "arm");

  refused("model", { parts: [{ ...BALL, id: "hand", parent: "arm" }] }, /hangs from a part that is not in the model: "arm"/);
  refused("model", { parts: [{ ...BALL, id: "a", parent: "a" }] }, /hangs from itself/);
  refused("model", { parts: [{ ...BALL, id: "a", parent: "b" }, { ...BALL, id: "b", parent: "a" }] }, /hangs from itself/);
  refused("model", { parts: [{ ...BALL, id: "a", parent: "c" }, { ...BALL, id: "b", parent: "a" }, { ...BALL, id: "c", parent: "b" }, { ...BALL, id: "d", parent: "a" }] }, /hangs from itself/);
  refused("model", { parts: [{ ...BALL, id: "a" }, { ...BALL, id: "a" }] }, /needs an id of its own/);
  refused("model", { parts: [{ ...BALL, id: "has space" }] }, /needs an id of its own/);

  const chain = (length) => ({ parts: Array.from({ length }, (_, index) => ({ ...BALL, id: `p${index}`, ...(index ? { parent: `p${index - 1}` } : {}) })) });
  assert.equal(model(chain(25)).parts[24].parent, "p23", "a part may have 24 parts above it");
  refused("model", chain(26), /chain of parents is longer than 24/);
});

test("a loft is a path of round or oval sections", () => {
  const made = model({ parts: [{ shape: "loft", path: [[0, 0, 0, 1], [0, 2, 0, 0.5, 0.25], [1, 3, -1, 0.2]] }] });
  assert.deepEqual(made.parts[0].path, [[0, 0, 0, 1, 1], [0, 2, 0, 0.5, 0.25], [1, 3, -1, 0.2, 0.2]], "four numbers are a round section, five an oval one");
  const points = (length) => Array.from({ length }, (_, index) => [0, index, 0, 1]);
  assert.equal(model({ parts: [{ shape: "loft", path: points(24) }] }).parts[0].path.length, 24);
  for (const path of [[[0, 0, 0, 1]], points(25), [], "0,0,0,1", [[0, 0, 0], [0, 1, 0]], [[0, 0, 0, 1], [0, 1, 0, 0]], [[0, 0, 0, 1], [0, 1, 0, 1, -2]], [[0, 0, 0, 1], [0, "1", 0, 1]], [[0, 0, 0, 1, 1, 1], [0, 1, 0, 1]]]) {
    refused("model", { parts: [{ shape: "loft", path }] }, /missing or out-of-range size for a loft/);
  }
  refused("model", { parts: [{ shape: "teapot" }] }, /extrude, loft\.$/);
});

test("every colour in a model is six hex digits, or it is not used", () => {
  const made = model({
    parts: [
      { ...BALL, color: "#AABBCC", color2: "#00FF7f", pattern: "stripes" },
      { ...BALL, color: "red", color2: "url(https://example.com/skin.png)" },
      { ...BALL, color: "#abc", color2: "#aabbccdd" },
      { ...BALL, color: "rgb(1,2,3)", color2: 255 },
    ],
    scene: { sky: ["#87CEEB", "#F0E0C0"], water: { level: -1, color: "blue" } },
  });
  assert.deepEqual(made.parts.map((part) => [part.color, part.color2]), [["#aabbcc", "#00ff7f"], ["", ""], ["", ""], ["", ""]]);
  assert.deepEqual(made.scene.sky, ["#87ceeb", "#f0e0c0"]);
  assert.deepEqual(made.scene.water, { level: -1, color: "#1d7fa6" }, "a sea with a bad colour gets the plain one");
  assert.equal(model({ parts: [BALL], scene: { sky: ["#87CEEB", "red"] } }).scene.sky, null, "a sky needs both of its colours");
  assert.equal(model({ parts: [BALL], scene: { sky: "#87ceeb" } }).scene.sky, null);
});

test("the world around a model and the place it is seen from are numbers", () => {
  assert.deepEqual(model({ parts: [BALL], scene: {} }).scene, { sky: null, sun: null, shadows: true, water: null, haze: 0, light: 1, sunColor: "", shade: "", stars: 0, disc: true });
  const made = model({ parts: [BALL], scene: { sun: [1, 2, 3], shadows: false, water: { level: 0.5, color: "#103050" }, haze: 4, light: 0 }, camera: { from: [5, 4, 3], to: [0, 1, 0] } });
  assert.deepEqual(made.scene, { sky: null, sun: [1, 2, 3], shadows: false, water: { level: 0.5, color: "#103050" }, haze: 1, light: 0.2, sunColor: "", shade: "", stars: 0, disc: true });
  assert.deepEqual(made.camera, { from: [5, 4, 3], to: [0, 1, 0] });
  assert.equal(model({ parts: [BALL], scene: { sun: [0, 0, 0], water: { color: "#103050" } } }).scene.sun, null, "a sun needs a direction");
  assert.equal(model({ parts: [BALL], scene: { water: { color: "#103050" } } }).scene.water, null, "a sea needs its level");
  assert.equal(model({ parts: [BALL], scene: "a beach" }).scene, null);
  for (const camera of [{ from: [1, 1, 1], to: [1, 1, 1] }, { from: [1, 1, 1] }, { from: [1, 1], to: [0, 0, 0] }, "front"]) assert.equal(model({ parts: [BALL], camera }).camera, null);
});

test("an animation moves parts that exist, with keys in order inside its length", () => {
  const made = model(WALKER);
  assert.deepEqual(made.animations, [{
    id: "walk", name: "walk", duration: 1, ease: false, loop: true,
    tracks: [{ part: "shin", rotation: [[0, 0, 0, 0], [0.5, 40, 0, 0], [1, 0, 0, 0]], position: null, scale: null }],
    events: [{ at: 0.5, sound: "step" }],
  }]);
  const once = model(walker((data) => { Object.assign(data.animations[0], { name: "Walk on", loop: false }); data.animations[0].tracks[0] = { part: "thigh", position: [[0, 0, 2, 0], [1, 0, 2, 1]] }; }));
  assert.deepEqual([once.animations[0].name, once.animations[0].loop, once.animations[0].tracks[0].rotation, once.animations[0].tracks[0].position], ["Walk on", false, null, [[0, 0, 2, 0], [1, 0, 2, 1]]]);
  assert.ok(widgetText(widget("model", WALKER)).includes("Animation walk: 1 s, loops, moves 1 part"));

  const track = (change) => walker((data) => change(data.animations[0].tracks[0], data.animations[0]));
  refused("model", track((it) => { it.part = "foot"; }), /moves a part that is not in the model: "foot"/);
  const keys = /needs rotation, position or scale keys, each \[seconds, x, y, z\], in order and within the duration \(at most 40\)/;
  refused("model", track((it) => { it.rotation = [[0.5, 0, 0, 0], [0.2, 40, 0, 0]]; }), keys);
  refused("model", track((it) => { it.rotation = [[0.5, 0, 0, 0], [0.5, 40, 0, 0]]; }), keys);
  refused("model", track((it) => { it.rotation = [[0, 0, 0, 0], [1.5, 40, 0, 0]]; }), keys);
  refused("model", track((it) => { it.rotation = [[-0.1, 0, 0, 0], [1, 40, 0, 0]]; }), keys);
  refused("model", track((it) => { it.position = [[0, 0, 0, 0], [2, 0, 1, 0]]; }), keys);
  refused("model", track((it) => { it.rotation = [[0, 0, 0]]; }), keys);
  refused("model", track((it) => { it.rotation = [[0, 0, "40", 0]]; }), keys);
  refused("model", track((it) => { it.rotation = []; }), keys);
  refused("model", track((it) => { delete it.rotation; }), keys);
  const many = (length) => Array.from({ length }, (_, index) => [index / 100, index, 0, 0]);
  refused("model", track((it) => { it.rotation = many(41); }), keys);
  assert.equal(model(track((it) => { it.rotation = many(40); })).animations[0].tracks[0].rotation.length, 40);
  refused("model", track((it, clip) => { clip.tracks.push({ part: "shin", position: [[0, 0, 0, 0]] }); }), /two tracks for "shin"/);
  refused("model", track((it, clip) => { clip.tracks = []; }), /needs 1 to 80 tracks/);
  for (const duration of [0.05, 31, "1", undefined]) refused("model", track((it, clip) => { clip.duration = duration; }), /needs a duration from 0\.1 to 30 seconds/);

  refused("model", track((it, clip) => { clip.events = [{ at: 0.5, sound: "roar" }]; }), /an event that needs a time within it and a sound from the model's sounds/);
  refused("model", track((it, clip) => { clip.events = [{ at: 1.5, sound: "step" }]; }), /an event that needs a time within it/);
  refused("model", track((it, clip) => { clip.events = [{ at: -0.1, sound: "step" }]; }), /an event that needs a time within it/);
  refused("model", track((it, clip) => { clip.events = [{ sound: "step" }]; }), /an event that needs a time within it/);
  refused("model", walker((data) => { delete data.sounds; }), /a sound from the model's sounds/);
  const events = (length) => track((it, clip) => { clip.events = Array.from({ length }, (_, index) => ({ at: index / 100, sound: "step" })); });
  assert.equal(model(events(24)).animations[0].events.length, 24);
  refused("model", events(25), /too many sound events: 24 is the most/);

  refused("model", walker((data) => { data.animations.push(structuredClone(data.animations[0])); }), /Each animation needs its own short id/);
  refused("model", walker((data) => { delete data.animations[0].id; }), /Each animation needs its own short id/);
  const clips = (length) => walker((data) => { data.animations = Array.from({ length }, (_, index) => ({ ...data.animations[0], id: `clip-${index}` })); });
  assert.equal(model(clips(12)).animations.length, 12);
  refused("model", clips(13), /at most 12 animations/);
});

test("a sound is layers of waves described in numbers", () => {
  const made = model({ parts: [BALL], sounds: [{ id: "step", layers: [{ wave: "noise", length: 0.2 }] }] });
  assert.deepEqual(made.sounds, [{
    id: "step", name: "step", duration: 0.2,
    layers: [{ wave: "noise", from: 220, to: 220, start: 0, length: 0.2, volume: 0.5, attack: 0.01, release: 0.1, filter: null, vibrato: null }],
  }]);
  const roar = model({ parts: [BALL], sounds: [{ id: "roar", name: "Roar", layers: [
    { wave: "sawtooth", from: 90, to: 60, length: 1.2, volume: 3, attack: 0.1, release: 0.5, filter: { type: "lowpass", from: 900, to: 300 }, vibrato: { rate: 7, depth: 12 } },
    { wave: "sine", from: 5, start: 0.5, length: 2, filter: { type: "notch", from: 900 }, vibrato: {} },
  ] }] }).sounds[0];
  assert.equal(roar.name, "Roar");
  assert.equal(roar.duration, 2.5, "a sound lasts until its last layer ends");
  assert.deepEqual(roar.layers[0], { wave: "sawtooth", from: 90, to: 60, start: 0, length: 1.2, volume: 1, attack: 0.1, release: 0.5, filter: { type: "lowpass", from: 900, to: 300 }, vibrato: { rate: 7, depth: 12 } });
  assert.deepEqual(roar.layers[1], { wave: "sine", from: 20, to: 20, start: 0.5, length: 2, volume: 0.5, attack: 0.01, release: 0.2, filter: null, vibrato: { rate: 6, depth: 10 } });
  assert.ok(widgetText(widget("model", WALKER)).includes("Sound step: 0.2 s"));

  const layer = { wave: "sine", length: 0.1 };
  const sound = (layers, id = "s") => ({ parts: [BALL], sounds: [{ id, layers }] });
  assert.equal(model(sound(Array(4).fill(layer))).sounds[0].layers.length, 4);
  refused("model", sound(Array(5).fill(layer)), /Sound "s" needs 1 to 4 layers/);
  refused("model", sound([]), /Sound "s" needs 1 to 4 layers/);
  for (const wave of ["organ", "kick", "https://example.com/roar.mp3", undefined]) refused("model", sound([{ ...layer, wave }]), /needs a wave: sine, square, sawtooth, triangle, noise\./);
  for (const length of [0.01, 7, undefined]) refused("model", sound([{ wave: "sine", length }]), /needs a length from 0\.02 to 6 seconds/);
  refused("model", sound([{ wave: "sine", start: 6, length: 3 }]), /longer than 8 seconds/);
  refused("model", sound([layer], "has space"), /Each sound needs its own short id/);
  refused("model", { parts: [BALL], sounds: [{ id: "s", layers: [layer] }, { id: "s", layers: [layer] }] }, /Each sound needs its own short id/);
  const sounds = (length) => ({ parts: [BALL], sounds: Array.from({ length }, (_, index) => ({ id: `s${index}`, layers: [layer] })) });
  assert.equal(model(sounds(16)).sounds.length, 16);
  refused("model", sounds(17), /at most 16 sounds/);
  // A sound has no field that names a file or an address: one that is sent is not kept.
  const kept = model({ parts: [BALL], sounds: [{ id: "s", src: "https://example.com/roar.mp3", layers: [{ ...layer, url: "file:///roar.wav" }] }] });
  assert.doesNotMatch(JSON.stringify(kept), /example\.com|roar\.wav/);
});

test("music is a tempo and tracks of notes, or of drum beats", () => {
  const made = model({ parts: [BALL], music: { name: "March", tempo: 120, tracks: [
    { wave: "square", notes: [[0, "E2", 1], [1, "F#3"], [2.5, 60, 0.5]] },
    { wave: "kick", volume: 0.9, notes: [0, 2, [3]] },
  ] } }).music;
  assert.deepEqual(made, { name: "March", tempo: 120, beats: 4, volume: 0.5, echo: 0, tracks: [
    { wave: "square", volume: 0.4, attack: 0.01, release: 0.08, pluck: false, notes: [{ beat: 0, midi: 40, beats: 1 }, { beat: 1, midi: 54, beats: 1 }, { beat: 2.5, midi: 60, beats: 0.5 }] },
    { wave: "kick", volume: 0.9, attack: 0.01, release: 0.08, pluck: false, notes: [{ beat: 0, midi: 0, beats: 0.25 }, { beat: 2, midi: 0, beats: 0.25 }, { beat: 3, midi: 0, beats: 0.25 }] },
  ] }, "one loop runs to the end of the last note, in whole beats");
  assert.equal(model({ parts: [BALL], music: { tempo: 120, beats: 16, tracks: [{ wave: "hat", notes: [0] }] } }).music.beats, 16);
  assert.ok(widgetText(widget("model", WALKER)).includes("Music: 100 beats a minute, 1 track"));

  const song = (track, more = {}) => ({ parts: [BALL], music: { tempo: 100, tracks: [track], ...more } });
  const note = /Each note is \[beat, note, beats\]/;
  for (const bad of [[0, "H2", 1], [0, "C#", 1], [0, "E22", 1], [0, 128, 1], [0, 60.5, 1], [0, "", 1], [0], [-1, "E2", 1], [0, "E2", 0], 4, "E2"]) {
    refused("model", song({ wave: "sine", notes: [[0, "E2", 1], bad] }), note);
  }
  refused("model", song({ wave: "snare", notes: [0, "two"] }), /A drum track's notes are beats/);
  refused("model", song({ wave: "snare", notes: [-1] }), /A drum track's notes are beats/);
  for (const wave of ["noise", "piano", undefined]) refused("model", song({ wave, notes: [[0, "E2", 1]] }), /needs a wave: sine, square, sawtooth, triangle, kick, snare, hat\./);
  refused("model", song({ wave: "sine", notes: [] }), /needs 1 to 256 notes/);
  for (const tempo of [39, 241, undefined]) refused("model", song({ wave: "sine", notes: [[0, "E2", 1]] }, { tempo }), /tempo from 40 to 240/);
  refused("model", song({ wave: "sine", notes: [[0, "E2", 1]] }, { tempo: 40, beats: 81 }), /at most two minutes/);
  const tracks = (length) => ({ parts: [BALL], music: { tempo: 100, tracks: Array(length).fill({ wave: "sine", notes: [[0, "E2", 1]] }) } });
  assert.equal(model(tracks(6)).music.tracks.length, 6);
  refused("model", tracks(7), /Music needs 1 to 6 tracks/);
  refused("model", tracks(0), /Music needs 1 to 6 tracks/);
  refused("model", { parts: [BALL], music: "a march" }, /music must be an object/);
});

test("a note is a letter with an octave, or a MIDI number", () => {
  assert.equal(noteNumber("A4"), 69);
  assert.equal(noteNumber("C#2"), 37);
  assert.equal(noteNumber("Bb1"), 34);
  assert.deepEqual(["C4", "c4", " E2 ", "F#3", "C-1", "G9", "B3", "Cb4", "E#4"].map(noteNumber), [60, 60, 40, 54, 0, 127, 59, 59, 65]);
  assert.deepEqual([0, 60, 127].map(noteNumber), [0, 60, 127]);
  for (const bad of ["H2", "A", "4", "", "A#", "Ax4", "A44", "A4 sharp", "G#9", "Cb-1", "A♯4", -1, 128, 60.5, NaN, Infinity, null, undefined, true, ["A4"], { note: "A4" }]) {
    assert.equal(noteNumber(bad), null, String(bad));
  }
});

test("the AI guidance gives the model's fields and limits as the checks have them", () => {
  // The Rust string as it is sent: without the line joins and the escapes.
  const source = read("../src-tauri/src/prompt.rs");
  const start = source.indexOf("pub(crate) const WIDGET_GUIDANCE");
  const opens = source.indexOf('"', start) + 1;
  const guidance = source.slice(opens, opens + source.slice(opens).search(/(?<!\\)";/)).replace(/\\\r?\n\s*/g, "").replaceAll('\\"', '"').replaceAll("\\n", "\n");
  for (const said of [
    "built from up to 400 parts", "box|sphere|cylinder|cone|capsule|torus|lathe|extrude|loft", 'a "path" of up to 24 points [x,y,z,radius] or [x,y,z,wide,tall]',
    '"pattern":"stripes|spots|scales|checker|hide|noise"', '"detail":"low|medium"', "Up to 12 animations of up to 30 seconds", "up to 40 in time order", 'at most 24 "events"',
    "Up to 16 sounds of up to 4 layers", "(sine|square|sawtooth|triangle|noise)", '"filter" (lowpass|highpass|bandpass)', "Music loops, up to 6 tracks", "kick|snare|hat",
  ]) assert.ok(guidance.includes(said), said);
  for (const field of ["id", "parent", "offset", "scale", "color2", "pattern_scale", "roughness", "metalness", "scenery", "shading", "ground", "style", "scene", "sky", "sun", "shadows", "water", "haze", "light", "camera", "animations", "duration", "loop", "tracks", "rotation", "position", "events", "sounds", "layers", "wave", "from", "to", "start", "length", "volume", "attack", "release", "filter", "vibrato", "music", "tempo", "notes"]) {
    assert.ok(guidance.includes(`"${field}"`), field);
  }
  // The patterns an AI is told of are the ones the checks accept, in the same order.
  const patterns = read("../src/genui.mjs").match(/const PATTERNS = \[([^\]]*)\]/)[1].match(/[a-z]+/g).filter((name) => name !== "none");
  assert.ok(guidance.includes(`"pattern":"${patterns.join("|")}"`), "the guidance's patterns are the checks' patterns");
  // An edit costs about 450 characters here and saves writing a whole card out again for each change.
  // A dashboard costs 281: its name among the types, one sentence and its shape. It saves posting
  // cards a second time to show them side by side, and an edit to one of them then updates both.
  // A film costs 28 here, its name and a pointer: its own guide is sent only when it is wanted.
  // Drawings and the anime card cost 48 together, in the same way.
  assert.ok(guidance.length <= 6376, `the guidance is sent with every request, so it stays short: ${guidance.length} characters`);
  assert.ok(guidance.includes('To show several cards together, post each as itself, then a dashboard {"columns":2,"items":[{"widget":"another-widget_id","span":2,"height":"short|medium|tall"}],"note":"..."}: up to 4 columns and 12 cards, never another dashboard, and an edit to a card shows there too. film: see Films below. '));
  // The limits an AI is told are the ones the check has, the shape it is shown draws, and every type the checks know is named.
  const checks = read("../src/genui.mjs");
  assert.match(checks, /const MAX_DASHBOARD_COLUMNS = 4;/);
  assert.match(checks, /const MAX_DASHBOARD_ITEMS = 12;/);
  assert.deepEqual(DASHBOARD_HEIGHTS, ["auto", "short", "medium", "tall"]);
  const shape = JSON.parse(guidance.match(/then a dashboard (\{.*?\}): up to 4 columns/)[1].replace("short|medium|tall", "tall"));
  assert.deepEqual(widget("dashboard", shape).data, { columns: 2, items: [{ widget: "another-widget_id", span: 2, height: "tall" }], note: "..." });
  assert.ok(guidance.includes(`"type":"${Object.keys(CORE_WIDGET_TYPES).join("|")}"`), "the types an AI is told of are the ones the checks know, in the same order");
  assert.ok(guidance.includes('emit a closed `widget-edit` fence, {"widget_id":"...","version":next,"remove":["data.parts[id=horn]"],"set":{"title":"...","data.parts[id=tail].color":"#5d7a3a","data.parts[+]":{...}}}'));
  assert.ok(guidance.includes("at most 64 changes"), "the limit an AI is told is the one the check has");
  assert.match(read("../src/genui.mjs"), /const MAX_EDIT_OPS = 64;/);
  assert.ok(!/skin image/i.test(guidance), "a skin image is the person's to choose: no AI is told of it");
  // The example in the guidance is a fragment: with the thigh its shin hangs from, it draws.
  const example = guidance.match(/model \(a 3D object[^{]*(\{"units".*?\}\]\}\}) where box/)[1].replace('"name":"...","shape":"box|sphere|cylinder|cone|capsule|torus|lathe|extrude|loft","position":[x,y,z],"rotation":[x,y,z],"color":"#rrggbb"', '"shape":"sphere","radius":1');
  const drawn = JSON.parse(example);
  drawn.parts.push({ id: "thigh", shape: "sphere", radius: 1 });
  const made = model(drawn);
  assert.deepEqual([made.parts[0].parent, made.parts[0].offset, made.animations[0].tracks[0].part, made.animations[0].events[0].sound, made.sounds[0].layers[0].wave, made.music.tracks[0].notes[0].midi], ["thigh", [0, -1, 0], "shin", "step", "noise", 40]);
});

test("the widget document's own examples draw, and it gives the model's limits as the checks have them", () => {
  const document = read("../docs/GENERATIVE_WIDGETS.md");
  const examples = closedFences(document).filter((example) => isWidgetLanguage(example.lang));
  const drawn = examples.map((example) => { const parsed = parseWidget(example.code); assert.ok(parsed.ok, parsed.error); return parsed.widget; });
  const leg = drawn.find((made) => made.id === "leg").data;
  assert.deepEqual([leg.parts[1].parent, leg.parts[1].shape, leg.parts[0].pattern, leg.animations[0].tracks.length, leg.animations[0].events[0].sound, leg.sounds[0].layers[0].filter.type, leg.music.tracks[1].wave, leg.music.beats],
    ["thigh", "loft", "scales", 2, "step", "lowpass", "kick", 4]);
  const plain = document.replace(/\s+/g, " ");
  for (const said of [
    "built from up to 400 `parts`", "`stripes`, `spots` or `checker`: a simple picture", "`hide`, `scales` or `noise`: a grown surface", "On a `lathe` or a `cone`, `hide` and `noise` are laid flat", "a chain of parents is at most 24 long", "each from 0.01 to 100", "a `path` of 2 to 24 points", "up to 12 `animations`", "from 0.1 to 30 seconds",
    "Its `tracks` (up to 80)", "up to 40 keys of each kind", "Its `events` (up to 24)", "or has more than 24 events is refused", "up to 16 `sounds`", "1 to 4 `layers`", "at most 8 seconds", "(0.02 to 6 seconds)",
    "a `tempo` from 40 to 240 beats a minute", "1 to 6 `tracks`", "at most two minutes", "up to 256 `notes`", "a MIDI number from 0 to 127",
  ]) assert.ok(plain.includes(said), said);
  // The dashboard's section gives its bounds as the check has them, and its example is one of the fences drawn above.
  assert.deepEqual(drawn.find((made) => made.id === "overview").data, { columns: 2, note: "The last hour.", items: [{ widget: "latency", span: 2, height: "auto" }, { widget: "errors", span: 1, height: "auto" }, { widget: "todo", span: 1, height: "tall" }] });
  for (const said of [
    "| `columns` | 1 to 4. 2 when left out. |", "1 to 12 items", "No card is named twice", "1 (the default) up to `columns`", "`short` (200 px), `medium` (320 px) or `tall` (480 px)",
    "more than 4 columns or 12 items", "a dashboard that names itself", "That is nineteen types", "**The cards still appear in the chat as themselves.**", "sent to the AI that drew *that card*",
    "four columns become two when the dashboard is narrower than 960 px, three become two under 720 px, and under 480 px there is one", "A dashboard draws the first model it names, and only while that cell is in view",
  ]) assert.ok(plain.includes(said), said);
  assert.equal(Object.keys(CORE_WIDGET_TYPES).length, 19);
  assert.deepEqual(Object.keys(WIDGET_TYPES).slice(0, 19), Object.keys(CORE_WIDGET_TYPES), "a feature's kind comes after them and replaces none");
  assert.match(plain, /Nothing an AI sends makes the card load anything\. A surface pattern is drawn by Consilium .* A sound is made by Consilium from numbers\. No field of a model holds a file or an address/);
  // Every pattern the checks accept is named, and none that they do not.
  const row = document.split("\n").find((line) => line.startsWith("| `pattern` |"));
  for (const name of ["stripes", "spots", "scales", "checker", "hide", "noise"]) {
    assert.ok(row.includes(`\`${name}\``), `the document names the pattern ${name}`);
    assert.equal(parseWidget(envelope("model", { parts: [{ shape: "sphere", radius: 1, pattern: name }] })).widget.data.parts[0].pattern, name);
  }
  // The one file a model card reads is a picture the person picks, and the card says the same.
  const card = read("../src/WidgetModel.tsx") + read("../src/model-build.ts");
  assert.ok(plain.includes("The only file the card reads is a picture you pick yourself with **Skin image**"));
  assert.ok(plain.includes("no more than 2,048 pixels on its longer side") && card.includes("2048 / Math.max(picture.width, picture.height)"));
  assert.ok(plain.includes("when the model has a part with a `pattern` that is not scenery") && card.includes('data.parts.some((part) => !part.scenery && part.pattern !== "none")'));
  assert.ok(plain.includes("picture (PNG, JPEG or WebP)") && card.includes('accept="image/png,image/jpeg,image/webp"'));
  assert.ok(plain.includes("**Remove skin image** puts the drawn pattern back") && card.includes('"Remove skin image" : "Skin image"'));
  assert.ok(plain.includes("A `lathe` marked as scenery (the ground, a hill) takes shadows and casts none") && card.includes('mesh.castShadow = !(part.scenery && part.shape === "lathe")'));
  // What the document says the app saves is what the app's own list allows.
  const allowed = read("../src-tauri/src/materials.rs").match(/const EXPORTED_BINARY_EXTENSIONS: \[&str; \d+\] = \[([^\]]*)\]/)[1].match(/[a-z0-9]+/g);
  assert.deepEqual(allowed, ["stl", "obj", "gltf", "glb", "csv", "png", "wav", "webm", "mp4"]);
  assert.ok(plain.includes(`only as ${allowed.slice(0, -1).map((name) => `\`.${name}\``).join(", ")} or \`.${allowed.at(-1)}\``), "the kinds of file a card may be saved as");
  // Text goes the way a material is saved; the card and the app agree on which names are text.
  const text = read("../src/WidgetCard.tsx").match(/const TEXT_KINDS = \/\\\.\(([a-z|]+)\)\$\/i;/)[1].split("|");
  assert.deepEqual(text, ["svg", "html", "md", "json", "txt"]);
  assert.ok(plain.includes(`ends in ${text.slice(0, -1).map((name) => `\`.${name}\``).join(", ")} or \`.${text.at(-1)}\` is text`), "the kinds of file saved as text");
  for (const name of text) {
    assert.ok(read("../src-tauri/src/materials.rs").includes(`"${name}"`), `the app saves .${name} as text`);
    assert.ok(!allowed.includes(name), `.${name} is never saved as bytes`);
  }
});

test("a widget can be kept beside the chat and sent back to its message", () => {
  const card = read("../src/WidgetCard.tsx");
  assert.match(card, /export function WidgetStage\(\)/);
  assert.match(card, /if \(!stage\) return null;/, "the chat column is untouched while nothing is pinned");
  assert.match(card, /\(!pinned \|\| \(pinned\.id === widget\.id && pinned\.by === by && pinned\.version < widget\.version\)\)\) pin\(here\)/, "an arriving widget never pushes out a different pinned one");
  assert.match(card, /aria-label=\{`Send \$\{widget\.title\} back to the chat`\} onClick=\{sendBack\}/);
  assert.match(card, /const closed = !staged && \(elsewhere \|\| \(minimized \? !\(kept \|\| hover\) : collapsed\)\);/, "sent back, it is minimized until hovered or clicked");
  assert.match(read("../src/App.tsx"), /<WidgetStage \/>\s*<section className="messages"/);
  const css = read("../src/genui.css");
  assert.match(css, /\.chat-column:has\(> \.genui-stage\) > \.messages \{[^}]*grid-column: 2;[^}]*zoom: 0\.8;/, "with a widget pinned, the chat is the smaller column on the right");
  assert.doesNotMatch(css, /^\.chat-column\s*\{/m, "the chat column's own layout is left alone");
  // A rule for every child of the column made the browser restyle the whole conversation on each
  // message. The column's children are named, and each one the app draws there is in the list.
  assert.doesNotMatch(css, /\.chat-column:has\([^)]*\) > \*/, "no rule for every child of the chat column");
  const named = /\.chat-column:has\(> \.genui-stage\) > :is\(([^)]*)\) \{ grid-column: 1 \/ -1; \}/.exec(css)?.[1].split(",").map((name) => name.trim());
  assert.deepEqual(named, [".status-dock", ".thinking-slot", ".composer"]);
  const column = /<section className="chat-column"[\s\S]*?\n        <\/footer>\n        <\/section>/.exec(read("../src/App.tsx"))?.[0] ?? "";
  const children = [...column.matchAll(/\n        <(\w+)([^\n]*)/g)].map((found) => /className=\{?[`"]([\w-]+)/.exec(found[2])?.[1] ?? found[1]);
  assert.deepEqual(children, ["StatusDock", "WidgetStage", "messages", "thinking-slot", "composer"], "a new child of the chat column needs a place in the pinned layout");
});

test("a widget is drawn from its data, never from markup the writer sent", () => {
  const bodies = readdirSync(new URL("../src/cards/", import.meta.url)).filter((file) => file.endsWith(".tsx"));
  const card = read("../src/WidgetCard.tsx") + read("../src/WidgetKinds.tsx") + bodies.map((file) => read(`../src/cards/${file}`)).join("");
  assert.doesNotMatch(card, /dangerouslySetInnerHTML|innerHTML\s*=|<iframe|new Function|\beval\(/, "the widget card builds every element itself");
  assert.match(card, /class DrawGuard extends Component/, "a widget whose drawing throws is replaced by its text");
  assert.match(card, /if \(!parsed\.ok\) return <WidgetFallback/);
  const app = read("../src/App.tsx");
  assert.match(app, /if \(fence\.closed && isWidgetLanguage\(fence\.lang\)\) return <WidgetCard/, "only a closed fence is drawn, so a half-written one stays text");
  // `conversation` is the card's own: the open one, or the one an answer on the Aurelia HUD is for.
  assert.match(app, /api\.send\(conversation, actionLine\(action\), to, 1\)/, "an action leaves as one typed line");
  const css = read("../src/genui.css");
  for (const token of ["--panel", "--border", "--accent", "--text", "--muted", "--danger"]) assert.ok(css.includes(`var(${token})`), `the shell uses ${token}`);
});

test("the approval card answers the AI and does not approve commands itself", () => {
  const card = read("../src/WidgetCard.tsx");
  assert.doesNotMatch(card, /api\.(approve|decide|runCommand|setAutoRun)|autoRun|respond\(/, "it has no path to the command approval");
  assert.match(card, /A command it then runs still follows your Auto-run setting\./);
});

test("what the workspace shows keeps its own colours whatever the app's theme is", () => {
  assert.deepEqual(PREVIEW_SCHEMES, ["native", "app", "light", "dark"]);
  assert.equal(readPreviewScheme(null), "native");
  assert.equal(readPreviewScheme("sepia"), "native");
  assert.deepEqual(["native", "app", "light", "dark"].map(nextPreviewScheme), ["app", "light", "dark", "native"]);
  // Native is the same answer under every app theme: the page gets this computer's setting.
  for (const appScheme of ["dark", "light", "normal"]) assert.equal(previewColorScheme("native", appScheme), "light dark");
  assert.equal(previewColorScheme("app", "dark"), "dark");
  assert.equal(previewColorScheme("app", "light"), "light");
  assert.equal(previewColorScheme("app", "normal"), "dark");
  assert.equal(previewColorScheme("light", "dark"), "light");
  assert.equal(previewColorScheme("dark", "light"), "dark");

  const css = read("../src/styles.css");
  assert.match(css, /\.project-workspace iframe \{\s*color-scheme: var\(--workspace-preview-scheme, light dark\);\s*\}/);
  // No theme rule reaches into a preview: no filter, blend or colour is put on its frame.
  for (const rule of css.matchAll(/\[data-theme[^{}]*\b(?:project-workspace|workspace)[^{}]*iframe[^{}]*\{([^}]*)\}/g)) {
    assert.doesNotMatch(rule[1], /filter|mix-blend-mode|background|opacity/, rule[0].slice(0, 120));
  }
  const panel = read("../src/ProjectWorkspace.tsx");
  assert.match(panel, /"--workspace-preview-scheme": previewColorScheme\(previewScheme,/);
});

test("the demo's document says what the demo's code does", () => {
  const document = read("../docs/DEMO.md").replace(/\s+/g, " ");
  const director = read("../src/DemoDirector.tsx"), guard = read("../src/demo-guard.mjs"), app = read("../src/App.tsx"), script = read("../src/demo-trex-script.ts");
  // Where it is played from, in the app and in a browser.
  assert.ok(document.includes("**Settings → App and updates**") && app.includes(">App and updates</h3>"));
  assert.ok(document.includes("**Play the demo**") && app.includes("▶ Play the demo") && app.includes("playDemo(currentRef.current"));
  assert.match(read("../vite.config.ts"), /server: \{ port: 1420, strictPort: true, host: "127\.0\.0\.1" \}/);
  assert.ok(document.includes("http://127.0.0.1:1420/?demo=trex>") && document.includes("http://127.0.0.1:1420/?demo=trex&auto=1>"));
  assert.ok(document.includes("http://127.0.0.1:1420/?demo=anime>") && document.includes("**Play the anime demo**") && app.includes("▶ Play the anime demo"));
  assert.ok(guard.includes('["trex", "anime"].find((name) => name === query.get("demo"))') && guard.includes("window.location.search = `?demo=${demo}`") && director.includes('query.get("auto") === "1"'));
  // The buttons it names are the ones on its cards; the way back is offered only inside the app.
  for (const label of ["Start the demo", "Back to Consilium", "Exit demo", "Play it again", "Look around"]) {
    assert.ok(document.includes(`**${label}**`) && director.includes(label), label);
  }
  assert.ok(director.includes('event.key === "Escape" && IN_SHELL') && /IN_SHELL && <button[^>]*onClick=\{closeDemo\}>Back to Consilium/.test(director));
  // Who speaks, in the order the document gives.
  const senders = [...script.matchAll(/\{ sender: "([a-z]+)", minutes:/g)].map((found) => found[1]);
  assert.deepEqual(senders, ["human", "claude", "claude", "gemini", "grok", "claude", "gemini", "deepseek", "gpt", "llama", "claude", "human", "gemini"]);
  const names = { human: "You", claude: "Claude", gemini: "Gemini", grok: "Grok", deepseek: "DeepSeek", gpt: "ChatGPT", llama: "Llama 3" };
  senders.forEach((sender, index) => assert.ok(document.includes(` ${index + 1}. ${names[sender]} `), `message ${index + 1} is from ${names[sender]}`));
  assert.ok(document.includes("Thirteen messages") && !document.includes(" 14. "));
  // What it leaves alone, and the limits it admits to.
  for (const stubbed of ["getItem", "setItem", "removeItem", "clear", "key"]) assert.ok(guard.includes(`Storage.prototype.${stubbed} = `), stubbed);
  assert.ok(read("../src/api.ts").includes("export const IN_APP = IN_SHELL && !DEMO_TOUR;"));
  assert.ok(document.includes("has not been tested on a real desktop yet"));
  assert.ok(document.includes("No AI is asked anything"));
  assert.ok(document.includes("put back when") && read("../src/demo-guard.mjs").includes("takeDemoReturn") && read("../src/App.tsx").includes("playDemo(currentRef.current, draftBox.current?.get() ?? \"\")"), "the demo returns to the conversation and unsent message it started from");
  assert.ok(read("../src/App.tsx").includes("{!(IN_SHELL && demoTour) && <MemoryInspector"), "the memory panel, which asks the app directly, is left out while the demo plays in the app");
});

// ---------------------------------------------------------------------------------------------
// Editing a widget without writing it out again.

const editFence = (edit) => "```widget-edit\n" + JSON.stringify(edit) + "\n```";
const KANBAN = { columns: [
  { id: "todo", title: "To do", cards: [{ id: "c1", title: "Fix the cache key", owner: "Claude" }, { id: "c2", title: "Write the test", owner: "GPT" }] },
  { id: "done", title: "Done", cards: [] },
] };

test("an edit names only what is different and makes the next version", () => {
  assert.ok(isWidgetEditLanguage("widget-edit") && isWidgetEditLanguage("Widget-Edit"));
  assert.ok(!isWidgetEditLanguage("widget") && !isWidgetLanguage("widget-edit"));
  const made = applyWidgetEdit(envelope("kanban", KANBAN), JSON.stringify({
    widget_id: "w1", version: 2,
    remove: ["data.columns[id=todo].cards[id=c1]"],
    set: {
      title: "Board, after the fix",
      "data.columns[id=done].cards[+]": { id: "c1", title: "Fix the cache key", owner: "Claude" },
      "data.columns[0].cards[id=c2].owner": "Gemini",
      "data.columns[1].title": "Finished",
    },
  }));
  assert.ok(made.ok, made.error);
  assert.deepEqual([made.id, made.version], ["w1", 2]);
  const parsed = parseWidget(made.source);
  assert.ok(parsed.ok, parsed.error);
  assert.equal(parsed.widget.title, "Board, after the fix");
  assert.equal(parsed.widget.version, 2);
  const [todo, done] = parsed.widget.data.columns;
  assert.deepEqual(todo.cards.map((card) => [card.id, card.owner]), [["c2", "Gemini"]]);
  assert.deepEqual(done.cards.map((card) => card.id), ["c1"]);
  assert.equal(done.title, "Finished");
});

test("an edit can reach a widget's data and its title, and nothing else", () => {
  const base = envelope("table", GOOD.table);
  const refused = (edit, why) => {
    const made = applyWidgetEdit(base, JSON.stringify({ widget_id: "w1", version: 2, ...edit }));
    assert.equal(made.ok, false, JSON.stringify(edit));
    if (why) assert.match(made.error, why);
  };
  // What a widget is cannot be edited, and an object's own machinery is never a key.
  for (const path of ["widget_id", "type", "version", "data.__proto__.polluted", "data.constructor.prototype.x", "__proto__", "data..rows", "data.rows[", "data.rows[x]", "data.rows[+].x", ".data", "data.", "", "data.rows[-1]"]) {
    refused({ set: { [path]: 1 } }, /is not a path this edit may use/);
  }
  assert.equal({}.polluted, undefined);
  refused({ set: { "data.rows[9]": ["a", 1] } }, /is not in the earlier version/);
  refused({ set: { "data.nothing.here": 1 } }, /leads nowhere/);
  refused({ remove: ["data.rows[id=missing]"] }, /is not in the earlier version/);
  refused({ remove: ["title"] }, /cannot be removed/);
  refused({}, /changes nothing/);
  refused({ set: Object.fromEntries(Array.from({ length: 65 }, (_, i) => [`data.k${i}`, i])) }, /at most 64/);
  refused({ remove: "data.rows[0]" }, /`remove` must be a list/);
  // The version must move forward, from the widget the edit names.
  assert.match(applyWidgetEdit(base, JSON.stringify({ widget_id: "w1", version: 1, set: { title: "x" } })).error, /next whole number/);
  assert.match(applyWidgetEdit(envelope("table", GOOD.table, { version: 5 }), JSON.stringify({ widget_id: "w1", version: 3, set: { title: "x" } })).error, /not newer/);
  assert.match(applyWidgetEdit(base, JSON.stringify({ widget_id: "other", version: 2, set: { title: "x" } })).error, /could not be read/);
  assert.match(readWidgetEdit("not json").error, /not one valid JSON object/);
  assert.match(readWidgetEdit("").error, /empty/);
});

test("an edited widget is checked whole, like one that was written out", () => {
  // The edit itself is well formed; what it makes is not a valid table, so nothing is drawn from it.
  const index = indexWidgets([
    message("e1", "claude", fence(envelope("table", GOOD.table))),
    message("e2", "claude", editFence({ widget_id: "w1", version: 2, set: { "data.columns": "not a list" } })),
    message("e3", "claude", editFence({ widget_id: "w1", version: 2, set: { "data.rows[+]": ["/upload", 95] } })),
  ]);
  assert.match(index.failed.get(editKey("e2", "w1", 2)), /After this edit the widget is not valid/);
  assert.equal(index.sources.has(editKey("e2", "w1", 2)), false);
  // The failed edit made no version, so the next edit still changes version 1.
  const made = parseWidget(index.sources.get(editKey("e3", "w1", 2)));
  assert.ok(made.ok, made.error);
  assert.deepEqual(made.widget.data.rows.map((row) => row[0]), ["/thumb", "/render", "/upload"]);
  assert.deepEqual(index.latest.get("w1"), { version: 2, sender: "claude", eventId: "e3" });
});

test("edits build on each other, and one without its widget says so", () => {
  const events = [
    message("e1", "claude", fence(envelope("kanban", KANBAN))),
    message("e2", "gpt", `Moved it.\n${editFence({ widget_id: "w1", version: 2, remove: ["data.columns[id=todo].cards[id=c1]"] })}`),
    message("e3", "claude", editFence({ widget_id: "w1", version: 3, set: { "data.columns[id=todo].cards[id=c2].title": "Write two tests" } })),
    message("e4", "claude", editFence({ widget_id: "ghost", version: 2, set: { title: "x" } })),
    message("e5", "human", editFence({ widget_id: "w1", version: 4, set: { title: "typed by a person" } })),
  ];
  const index = indexWidgets(events);
  const third = parseWidget(index.sources.get("w1@3"));
  assert.ok(third.ok, third.error);
  assert.deepEqual(third.widget.data.columns[0].cards.map((card) => card.title), ["Write two tests"], "the second edit changed what the first one made");
  assert.equal(index.sources.get(editKey("e3", "w1", 3)), index.sources.get("w1@3"));
  assert.deepEqual(index.latest.get("w1"), { version: 3, sender: "claude", eventId: "e3" }, "a person's message draws no widget");
  assert.match(index.failed.get(editKey("e4", "ghost", 2)), /not in the newest messages of this conversation/);
  // Built again for the next event, the same edits give the same sources without being redone.
  const again = indexWidgets([...events, message("e6", "claude", "Done.")]);
  assert.equal(again.sources.get("w1@3"), index.sources.get("w1@3"));
});

test("an edit of a large model is a fraction of the model", () => {
  const parts = Array.from({ length: 120 }, (_, i) => ({ id: `p${i}`, name: `Part ${i}`, shape: "box", size: [1, 2, 3], position: [i, 0, 0], color: "#445566" }));
  const base = envelope("model", { units: "mm", parts });
  const edit = JSON.stringify({ widget_id: "w1", version: 2, set: { "data.parts[id=p77].color": "#aa3311" } });
  const made = applyWidgetEdit(base, edit);
  assert.ok(made.ok, made.error);
  const parsed = parseWidget(made.source);
  assert.ok(parsed.ok, parsed.error);
  assert.equal(parsed.widget.data.parts[77].color, "#aa3311");
  assert.equal(parsed.widget.data.parts[76].color, "#445566");
  assert.ok(edit.length * 50 < base.length, `${edit.length} characters against ${base.length}`);
});

test("the chat draws an edit through the same card as a widget written out", () => {
  const app = read("../src/App.tsx");
  assert.match(app, /if \(fence\.closed && isWidgetEditLanguage\(fence\.lang\)\) return <WidgetEditCard key=\{i\} source=\{fence\.code\} eventId=\{event\.id\}/);
  const card = read("../src/WidgetCard.tsx");
  assert.match(card, /const made = index\.sources\.get\(key\);/);
  assert.match(card, /return <WidgetCard source=\{made\} by=\{by\}/, "what the edit made goes through parseWidget in WidgetCard");
});

// ---------------------------------------------------------------------------------------------
// A dashboard: a grid of other cards of the same conversation, named by their ids.

/** One AI's message drawing one card under its own id. */
const posts = (event, sender, id, type, data, more = {}) => message(event, sender, fence(envelope(type, data, { widget_id: id, ...more })));
const BOARD = { columns: 2, items: [{ widget: "latency", span: 2 }, "launch", { widget: "ghost", height: "short" }, "broken"] };

test("a dashboard names other cards and holds none of its own", () => {
  const made = widget("dashboard", GOOD.dashboard);
  assert.deepEqual(made.data, { columns: 2, note: "The last hour.", items: [{ widget: "latency", span: 2, height: "auto" }, { widget: "errors", span: 1, height: "auto" }, { widget: "todo", span: 1, height: "tall" }] });
  assert.deepEqual(widgetText(made), ["The last hour.", "2 columns of cards: latency (2 wide), errors, todo"]);
  // What is left out has a plain default, and an id alone is a cell one column wide.
  assert.deepEqual(widget("dashboard", { items: ["latency", { widget: "errors" }] }).data, { columns: 2, note: "", items: [{ widget: "latency", span: 1, height: "auto" }, { widget: "errors", span: 1, height: "auto" }] });
  assert.deepEqual(widgetText(widget("dashboard", { columns: 1, items: ["latency"] })), ["1 column of cards: latency"]);
  assert.equal(widget("dashboard", { items: ["a"], note: "x".repeat(500) }).data.note.length, 240);
  // It sends nothing of its own: what is clicked in a cell is the action of the card in that cell.
  assert.deepEqual(WIDGET_TYPES.dashboard.actions, {});
  assert.equal(actionEvent(made, "vote", { options: ["a"] }), null);
  assert.deepEqual(actionEvent(made, CHANGE_ACTION, { text: "put the errors first" }).payload, { text: "put the errors first" });
  // Loading, it needs no items yet, like any card.
  assert.ok(parseWidget(envelope("dashboard", {}, { lifecycle_state: "loading" })).ok);
});

test("a dashboard is refused outside its bounds, with a sentence that says why", () => {
  const items = (length) => Array.from({ length }, (_, index) => `card-${index}`);
  for (const columns of [1, 2, 3, 4]) assert.equal(widget("dashboard", { columns, items: [{ widget: "a", span: columns }] }).data.items[0].span, columns);
  for (const columns of [0, 5, -1, 2.5, "2", null]) refused("dashboard", { columns, items: ["a"] }, /A dashboard has 1 to 4 columns\./);
  assert.equal(widget("dashboard", { columns: 4, items: items(12) }).data.items.length, 12);
  refused("dashboard", { columns: 4, items: items(13) }, /at most 12 cards/);
  for (const none of [[], undefined, "latency", { widget: "latency" }]) refused("dashboard", { items: none }, /needs at least one item, each naming a card/);
  // A cell is at least one column wide and never wider than the grid.
  for (const span of [0, 3, -1, 1.5, "2"]) refused("dashboard", { columns: 2, items: [{ widget: "a", span }] }, /"a" has a span outside 1 to 2, the dashboard's columns\./);
  refused("dashboard", { items: [{ widget: "a", span: 3 }] }, /span outside 1 to 2/);
  for (const height of DASHBOARD_HEIGHTS) assert.equal(widget("dashboard", { items: [{ widget: "a", height }] }).data.items[0].height, height);
  for (const height of ["huge", "300px", 300, "", null]) refused("dashboard", { items: [{ widget: "a", height }] }, /"a" has a height that is not one of auto, short, medium, tall\./);
  // Each card once.
  refused("dashboard", { items: ["a", "b", { widget: "a", span: 2 }] }, /shows each card once: "a" is named twice/);
  // An item names a card, by an id a card could have.
  for (const item of [42, null, ["a"], true]) refused("dashboard", { items: [item] }, /Each dashboard item must name a card/);
  for (const item of [{}, { widget: "has space" }, { widget: "" }, { id: "a" }, { widget: ["a"] }, "has space", "x".repeat(65)]) refused("dashboard", { items: [item] }, /needs `widget`: the `widget_id` of a card/);
  // Refused, it is shown as text like any other card that fails.
  const source = envelope("dashboard", { columns: 9, items: ["a"] });
  assert.deepEqual(widgetFallback(source, parseWidget(source).error).title, "A widget");
});

test("a dashboard never holds a dashboard", () => {
  // Written inside it: an item that carries a card instead of naming one is refused, whatever the card is.
  const inside = /names a card by its `widget_id` and holds none of its own, so a dashboard cannot hold a dashboard/;
  refused("dashboard", { items: [{ widget: "inner", type: "dashboard", data: { items: ["a"] } }] }, inside);
  refused("dashboard", { items: [{ type: "dashboard", items: ["a"] }] }, inside);
  refused("dashboard", { items: [{ widget: "latency", data: GOOD.chart }] }, inside);
  for (const field of ["type", "data", "items", "title", "version", "lifecycle_state"]) refused("dashboard", { items: [{ widget: "a", [field]: 1 }] }, inside);
  // Naming itself.
  refused("dashboard", { items: ["a", "w1"] }, /A dashboard cannot hold itself\./);
  assert.match(parseWidget(envelope("dashboard", { items: [{ widget: "board" }] }, { widget_id: "board" })).error, /cannot hold itself/);
  // Naming another dashboard passes the check, which sees one card at a time. The cell is then
  // never drawn: two dashboards that name each other are two cards with one empty cell each.
  const index = indexWidgets([
    posts("e1", "claude", "latency", "chart", GOOD.chart),
    posts("e2", "claude", "outer", "dashboard", { items: ["latency", "inner"] }),
    posts("e3", "gpt", "inner", "dashboard", { items: ["outer", "latency"] }),
  ]);
  assert.deepEqual([index.types.get("latency"), index.types.get("outer"), index.types.get("inner")], ["chart", "dashboard", "dashboard"]);
  const outer = dashboardCells(parseWidget(index.sources.get("outer@1")).widget.data, index);
  assert.deepEqual(outer.map((cell) => cell.state), ["card", "nested"]);
  assert.equal(outer[1].reason, "`inner` is a dashboard, and a dashboard does not hold another.");
  assert.equal(outer[1].source, undefined, "a nested dashboard hands the cell nothing to draw");
  assert.deepEqual(dashboardCells(parseWidget(index.sources.get("inner@1")).widget.data, index).map((cell) => cell.state), ["nested", "card"]);
  // And whatever the conversation holds, the card that draws a cell never draws a dashboard in it.
  const card = read("../src/WidgetCard.tsx");
  assert.match(card, /\{widget\.type === "dashboard" && !cell && <DashboardWidget data=\{widget\.data\} \/>\}/);
  assert.equal(card.match(/<DashboardWidget /g).length, 1, "a dashboard is drawn in one place, and that place is not a cell");
});

test("a cell shows the newest version of its card, or says why it has nothing to draw", () => {
  const events = [
    posts("e1", "gpt", "latency", "chart", GOOD.chart),
    posts("e2", "gemini", "launch", "poll", GOOD.poll),
    posts("e3", "grok", "broken", "stats", { items: [{ label: "CPU", value: 42, percent: 140 }] }),
    posts("e4", "claude", "board", "dashboard", BOARD),
  ];
  const index = indexWidgets(events);
  const board = parseWidget(index.sources.get("board@1")).widget;
  const cells = dashboardCells(board.data, index);
  assert.deepEqual(cells.map((cell) => [cell.widget, cell.span, cell.height, cell.state]), [["latency", 2, "auto", "card"], ["launch", 1, "auto", "card"], ["ghost", 1, "short", "missing"], ["broken", 1, "auto", "failed"]]);
  assert.deepEqual([cells[0].type, cells[0].version, cells[0].sender], ["chart", 1, "gpt"]);
  assert.deepEqual([cells[1].type, cells[1].version, cells[1].sender], ["poll", 1, "gemini"]);
  // What a cell draws is the index's own source, the very string, so the card is not checked again for being in a dashboard.
  assert.equal(cells[0].source, index.sources.get("latency@1"));
  assert.equal(parseWidget(cells[1].source).widget.data.question, "Which store?");
  assert.equal(cells[2].reason, "No card named `ghost` is in this conversation yet.");
  assert.equal(cells[3].reason, 'The card `broken` did not pass its check: "CPU" has a percent outside 0 to 100.');
  assert.equal(index.latest.has("broken"), false, "a card that fails its check makes no version");
  // A missing or failed card is that cell's matter only: the dashboard itself is a good card.
  assert.equal(board.state, "ready");

  // The card arrives, or is written again correctly: the same dashboard now draws it.
  const later = indexWidgets([...events,
    posts("e5", "deepseek", "ghost", "table", GOOD.table),
    posts("e6", "grok", "broken", "stats", GOOD.stats),
  ]);
  assert.deepEqual(dashboardCells(board.data, later).map((cell) => [cell.state, cell.type, cell.sender]), [["card", "chart", "gpt"], ["card", "poll", "gemini"], ["card", "table", "deepseek"], ["card", "stats", "grok"]]);
  assert.equal(later.broken.has("broken"), false);
  // A good card followed by a version that fails keeps its last good version, in the chat and in the cell.
  const worse = indexWidgets([...events, posts("e5", "gpt", "latency", "chart", { kind: "pie", series: [] }, { version: 2 })]);
  const kept = dashboardCells(board.data, worse)[0];
  assert.deepEqual([kept.state, kept.version], ["card", 1]);
  // A fence whose id cannot be read is nobody's card.
  assert.equal(indexWidgets([message("e1", "gpt", fence('{"widget_id":'))]).broken.size, 0);
  // An index made by hand, as the router's tests make them, still gives cells.
  assert.deepEqual(dashboardCells(board.data, { latest: new Map(), sent: new Map(), sources: new Map() }).map((cell) => cell.state), ["missing", "missing", "missing", "missing"]);
});

test("an edit to a card reaches the dashboard, and the dashboard is not sent again", () => {
  const events = [
    posts("e1", "llama", "latency", "table", GOOD.table),
    posts("e2", "claude", "board", "dashboard", { columns: 1, items: ["latency"] }),
    message("e3", "gpt", editFence({ widget_id: "latency", version: 2, set: { title: "p95 by endpoint, corrected", "data.rows[+]": ["/upload", 95] } })),
  ];
  const before = indexWidgets(events.slice(0, 2));
  const index = indexWidgets(events);
  const board = parseWidget(index.sources.get("board@1")).widget;
  assert.equal(dashboardCells(board.data, before)[0].version, 1);
  const [cell] = dashboardCells(board.data, index);
  assert.deepEqual([cell.state, cell.type, cell.version, cell.sender], ["card", "table", 2, "gpt"], "the cell shows what the edit made, and whose edit it was");
  const shown = parseWidget(cell.source).widget;
  assert.equal(shown.title, "p95 by endpoint, corrected");
  assert.deepEqual(shown.data.rows.map((row) => row[0]), ["/thumb", "/render", "/upload"]);
  // The dashboard itself is the card it was: one version, one message.
  assert.deepEqual(index.latest.get("board"), { version: 1, sender: "claude", eventId: "e2" });
  assert.equal(index.sources.get("board@1"), before.sources.get("board@1"));
  // The conversation moves on; the cell is handed the same string, so the card that draws it keeps what it read.
  const again = indexWidgets([...events, message("e4", "claude", "Done.")]);
  assert.equal(dashboardCells(board.data, again)[0].source, cell.source);
  const card = read("../src/WidgetCard.tsx");
  assert.match(card, /const cells = useMemo\(\(\) => dashboardCells\(data, index\), \[data, index\]\);/);
  assert.match(card, /const result = parseWidget\(source\);[\s\S]*?\[source, eventId\]\);/, "a card is checked once for each source it is given");
});

test("an action in a cell is the card's own: the same router, the same line, to the AI that drew that card", async () => {
  const events = [
    posts("e1", "gemini", "launch", "poll", GOOD.poll),
    posts("e2", "claude", "board", "dashboard", { columns: 1, items: ["launch"] }),
  ];
  let index = indexWidgets(events);
  const sent = [];
  // As WidgetCard.tsx delivers: the author is whoever drew the card the action names.
  const router = createActionRouter({ index: () => index, deliver: (event, card) => { sent.push({ line: actionLine(event), to: index.latest.get(card.id).sender }); } });
  const board = parseWidget(index.sources.get("board@1")).widget;
  const inCell = parseWidget(dashboardCells(board.data, index)[0].source).widget;
  assert.deepEqual(await router.dispatch(inCell, "vote", { options: ["redis"] }), { ok: true });
  assert.equal(sent.length, 1);
  assert.equal(sent[0].to, "gemini", "the answer goes to the AI that drew the vote, not the one that drew the dashboard");
  assert.equal(sent[0].line, 'WIDGET-ACTION: {"action":"vote","payload":{"options":["redis"]},"version":1,"widget_id":"launch"}');
  // It is the line a click on the card in the chat sends, to the letter.
  const inChat = parseWidget(index.sources.get("launch@1")).widget;
  assert.equal(actionLine(actionEvent(inChat, "vote", { options: ["redis"] })), sent[0].line);
  // Once the chat holds the answer, the card is answered wherever it is drawn.
  index = indexWidgets([...events, message("e3", "human", sent[0].line, 60)]);
  assert.deepEqual(index.sent.get("launch@1").map((taken) => [taken.action, taken.at]), [["vote", 60]]);
  assert.equal(index.sent.has("board@1"), false, "nothing is recorded against the dashboard");
  const fresh = createActionRouter({ index: () => index, deliver: () => { sent.push("again"); } });
  assert.deepEqual(await fresh.dispatch(inChat, "vote", { options: ["mem"] }), { ok: false, reason: "answered" });
  assert.deepEqual(await fresh.dispatch(parseWidget(dashboardCells(board.data, index)[0].source).widget, "vote", { options: ["mem"] }), { ok: false, reason: "answered" });
  // A newer version of the card replaces it in the cell too, so the old one takes no answer from anywhere.
  index = indexWidgets([...events, posts("e4", "gemini", "launch", "poll", GOOD.poll, { version: 2 })]);
  assert.equal(dashboardCells(board.data, index)[0].version, 2);
  assert.deepEqual(await fresh.dispatch(inCell, "vote", { options: ["mem"] }), { ok: false, reason: "superseded" });
  // The dashboard has no vote of its own to send.
  assert.deepEqual(await fresh.dispatch(board, "vote", { options: ["mem"] }), { ok: false, reason: "unknown-action" });
  assert.equal(sent.length, 1);

  const card = read("../src/WidgetCard.tsx");
  // A cell is drawn by the card every message uses, so its clicks go through the one router.
  assert.match(card, /\? <WidgetCard key=\{`\$\{cell\.widget\}@\$\{cell\.version\}`\} source=\{cell\.source\} by=\{hubNameOf\(cell\.sender\)\}/);
  assert.equal(card.match(/createActionRouter\(/g).length, 2, "one router for the open conversation, and one for an answer from the HUD to another");
  assert.match(card, /return hubDeliver\(event, widget, hubIndex\.latest\.get\(widget\.id\), hubConversation \?\? undefined\);/);
  assert.match(card, /const result = await router\.dispatch\(widget, action, payload\);/);
});

test("a card in a cell is compact, and a dashboard draws one 3D model at a time", () => {
  const card = read("../src/WidgetCard.tsx");
  // No pin, no collapse, no HUD button, no exports, no arrival of its own.
  assert.match(card, /\{!staged && !elsewhere && !cell && \(\s*<button type="button" className="genui-pin" data-chat-hint="Keep this beside the chat/);
  assert.match(card, /\{!staged && !elsewhere && !cell && \(\s*<button type="button" className="genui-collapse"/);
  // Both the interactive HUD and the diagram snapshot share the compact-cell guard.
  assert.match(card, /const canSend = [^;]*&& !cell && aureliaLink\.ready\(\)/);
  assert.match(card, /const offerHud = conversation && canSend &&/);
  assert.match(card, /<DiagramWidget[^>]*conversation=\{canSend && !locked &&/);
  assert.match(card, /\{widget\.data && visual && !cell && \(/);
  assert.match(card, /const Frame = staged \|\| cell \? Fragment : CardReveal;/);
  assert.match(card, /if \(reveal && !staged && !cell && widget\.state !== "error"/, "a card in a cell never pins itself");
  assert.match(card, /<WidgetCard key=[^\n]*at=\{0\}\n\s*cell=\{\{/, "a cell is not given `reveal`, so nothing in it arrives");
  // Each 3D view is a WebGL context. One is drawn, by the model card's own in-view rule; the rest wait for a click.
  assert.match(card, /const drawnModel = asked !== null && models\.includes\(asked\) \? asked : models\[0\];/);
  assert.match(card, /cell=\{\{ holdModel: THREE_D\.has\(cell\.type \?\? ""\) && cell\.widget !== drawnModel, drawModel: \(\) => setAsked\(cell\.widget\) \}\}/);
  assert.match(card, /\{widget\.type === "model" && \(cell\?\.holdModel\s*\? <ModelOnHold draw=\{cell\.drawModel\} \/>/);
  assert.match(card, /const THREE_D = new Set\(\["model", "film"\]\);/, "a film is a 3D view too");
  assert.match(card, /\{widget\.type === "film" && \(cell\?\.holdModel\s*\? <ModelOnHold draw=\{cell\.drawModel\} \/>/);
  for (const view of ["../src/WidgetModel.tsx", "../src/WidgetFilm.tsx"]) assert.match(read(view), /new IntersectionObserver\(/);
  // The grid follows its own width, so it folds beside the chat as it does in a message.
  const css = read("../src/genui.css");
  assert.match(css, /\.genui-dashboard \{[^}]*container: genui-dashboard \/ inline-size;/);
  for (const columns of [2, 3, 4]) assert.ok(css.includes(`.genui-dashboard-grid[data-columns="${columns}"] { grid-template-columns: repeat(${columns}, minmax(0, 1fr)); }`), `${columns} columns`);
  assert.match(css, /@container genui-dashboard \(max-width: 959px\) \{\s*\.genui-dashboard-grid\[data-columns="4"\] \{ grid-template-columns: repeat\(2, minmax\(0, 1fr\)\); \}/);
  assert.match(css, /@container genui-dashboard \(max-width: 719px\) \{\s*\.genui-dashboard-grid\[data-columns="3"\] \{ grid-template-columns: repeat\(2, minmax\(0, 1fr\)\); \}/);
  assert.match(css, /@container genui-dashboard \(max-width: 479px\) \{\s*\.genui-dashboard-grid\[data-columns\] \{ grid-template-columns: minmax\(0, 1fr\); \}/);
  for (const [height, px] of [["short", 200], ["medium", 320], ["tall", 480]]) assert.ok(css.includes(`.genui-cell[data-height="${height}"] > .genui-card { flex: none; height: ${px}px; }`), height);
  // The demo's dashboard arranges cards its scene already has.
  const demo = read("../src/demo.ts");
  const shown = JSON.parse(demo.match(/card\("overview", "dashboard", "Ridgeline Loop at a glance", (\{.*?\})\)\}`/)[1].replace(/(\w+):/g, '"$1":'));
  assert.deepEqual(widget("dashboard", shown).data.items.map((item) => item.widget), ["climb", "visitors", "forecast", "waypoints"]);
  for (const item of shown.items) assert.ok(demo.includes(`card("${item.widget}", "`), `the demo has a card named ${item.widget}`);
});
