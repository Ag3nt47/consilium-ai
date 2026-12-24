import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  ACTION_PREFIX, CHANGE_ACTION, WIDGET_TYPES, actionEvent, actionLine, cardRef, chartCsv, createActionRouter, indexWidgets,
  isReplaced,
  isWidgetLanguage, parseWidget, readActionLine, widgetFallback, widgetText,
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
const fence = (source) => "```widget\n" + source + "\n```";
const message = (id, sender, text, ts = 1, more = {}) => ({ id, sender, kind: "message", text, ts, ...more });
const CLAUDE = { sender: "claude" };
/** The card as it stands in message `id`. */
const inMessage = (made, id = "e1") => cardRef({ id }, made);
const none = () => ({ latest: new Map(), newest: new Map(), sent: new Map() });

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
};

test("every registered type draws from a good payload and says itself in text", () => {
  assert.deepEqual(Object.keys(GOOD).sort(), Object.keys(WIDGET_TYPES).sort());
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
  assert.equal(actionEvent(gate, inMessage(gate), "delete_everything"), null, "a type sends only the actions it lists");
  assert.equal(actionEvent(widget("chart", GOOD.chart), inMessage(widget("chart", GOOD.chart)), "approve_once"), null);
  const event = actionEvent(gate, inMessage(gate), "approve_once");
  assert.deepEqual({ ...event, key: undefined }, { widget_id: "w1", version: 1, action: "approve_once", card: inMessage(gate), payload: {}, key: undefined });
  const line = actionLine(event);
  assert.ok(line.startsWith(`${ACTION_PREFIX} {`) && !line.includes("\n"));
  assert.deepEqual(readActionLine(line), event);
  assert.equal(readActionLine(`Sure.\n${line}`), null, "an action is the whole message or it is not one");
  // The same payload is the same action whatever order its keys were written in.
  const tree = widget("tree", GOOD.tree);
  assert.equal(actionEvent(tree, inMessage(tree), "retry_task", { node: "a", why: "flaky" }).key, actionEvent(tree, inMessage(tree), "retry_task", { why: "flaky", node: "a" }).key);
  assert.equal(readActionLine("WIDGET-ACTION: not json"), null);
  assert.equal(readActionLine("no action here"), null);
});

test("the index is rebuilt from the chat: newest version per widget, and what was already sent", () => {
  const v1 = fence(envelope("approval", GOOD.approval));
  const v2 = fence(envelope("approval", GOOD.approval, { version: 2 }));
  const sent = actionLine(actionEvent(widget("approval", GOOD.approval), inMessage(widget("approval", GOOD.approval)), "reject"));
  const index = indexWidgets([
    message("e1", "claude", `Please decide.\n${v1}`),
    message("e2", "human", sent, 50),
    message("e3", "claude", v2),
    message("e4", "gpt", fence("not a widget at all")),
    message("e5", "claude", "WIDGET-ACTION: {\"widget_id\":\"w1\",\"version\":2,\"action\":\"approve_once\"}"),
  ]);
  const first = inMessage(widget("approval", GOOD.approval));
  const second = inMessage(widget("approval", GOOD.approval, { version: 2 }), "e3");
  assert.deepEqual(index.latest.get("w1"), { version: 2, card: second });
  assert.equal(index.sent.get(first).length, 1);
  assert.equal(index.sent.get(first)[0].at, 50);
  assert.equal(index.sent.has(second), false, "only the person's own messages count as actions");
});

test("the router sends an action once, and never for a widget that has been replaced or answered", async () => {
  const delivered = [];
  let index = { latest: new Map([["w1", { version: 1, card: "e1~x" }]]), newest: new Map(), sent: new Map() };
  const router = createActionRouter({ index: () => index, deliver: (event) => { delivered.push(event.action); } });
  const gate = widget("approval", GOOD.approval);

  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "launch_missiles"), { ok: false, reason: "unknown-action" });
  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "approve_once"), { ok: true });
  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "approve_once"), { ok: true, repeated: true }, "a double click sends nothing more");
  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "reject"), { ok: false, reason: "answered" }, "one answer per version");
  assert.deepEqual(delivered, ["approve_once"]);

  // After a restart the router is new, but the chat still says what was sent.
  index = { ...index, sent: new Map([[inMessage(gate), [{ ...actionEvent(gate, inMessage(gate), "approve_once"), at: 5 }]]]) };
  const restarted = createActionRouter({ index: () => index, deliver: (event) => { delivered.push(event.action); } });
  assert.deepEqual(await restarted.dispatch(gate, inMessage(gate), CLAUDE, "approve_once"), { ok: true, repeated: true });
  assert.deepEqual(await restarted.dispatch(gate, inMessage(gate), CLAUDE, "approve_session"), { ok: false, reason: "answered" });

  const stale = widget("approval", GOOD.approval, { lifecycle_state: "stale" });
  index = { latest: new Map([["w1", { version: 2, card: "e3~x" }]]), newest: new Map(), sent: new Map() };
  assert.deepEqual(await restarted.dispatch(gate, inMessage(gate), CLAUDE, "approve_once"), { ok: false, reason: "superseded" });
  assert.deepEqual(await restarted.dispatch(stale, inMessage(stale), CLAUDE, "approve_once"), { ok: false, reason: "not-ready" });
  assert.deepEqual(delivered, ["approve_once"]);
});

test("an action that could not be delivered may be tried again, and tree actions repeat per node", async () => {
  let fail = true;
  const delivered = [];
  const index = none();
  const router = createActionRouter({ index: () => index, deliver: async (event) => { if (fail) throw new Error("offline"); delivered.push(`${event.action}:${event.payload.node ?? ""}`); } });
  const gate = widget("approval", GOOD.approval);
  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "reject"), { ok: false, reason: "failed" });
  fail = false;
  assert.deepEqual(await router.dispatch(gate, inMessage(gate), CLAUDE, "reject"), { ok: true });
  const tree = widget("tree", GOOD.tree, { widget_id: "t1" });
  assert.deepEqual(await router.dispatch(tree, inMessage(tree), CLAUDE, "pause_task", { node: "a" }), { ok: true });
  assert.deepEqual(await router.dispatch(tree, inMessage(tree), CLAUDE, "pause_task", { node: "root" }), { ok: true });
  assert.deepEqual(await router.dispatch(tree, inMessage(tree), CLAUDE, "pause_task", { node: "a" }), { ok: true, repeated: true });
  assert.deepEqual(delivered, ["reject:", "pause_task:a", "pause_task:root"]);
});

test("each new type refuses data it cannot draw, with a sentence that says why", () => {
  const refused = (type, data) => { const parsed = parseWidget(envelope(type, data)); assert.equal(parsed.ok, false, `${type} ${JSON.stringify(data).slice(0, 60)}`); assert.ok(parsed.error.length > 10); };
  refused("model", { parts: [] });
  refused("model", { parts: [{ shape: "teapot" }] });
  refused("model", { parts: [{ shape: "box", size: [1, 0, 3] }] });
  refused("model", { parts: [{ shape: "lathe", profile: [[1, 0]] }] });
  refused("model", { parts: Array.from({ length: 201 }, () => ({ shape: "sphere", radius: 1 })) });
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
  let index = none();
  const router = createActionRouter({ index: () => index, deliver: async (action) => { delivered.push(actionLine(action)); } });
  assert.deepEqual(await router.dispatch(widget, inMessage(widget), CLAUDE, "submit", { values: { width: 215, rim: "16" } }), { ok: true });
  const got = readActionLine(delivered[0]);
  assert.deepEqual([got.widget_id, got.version, got.action, got.payload], ["size", 1, "submit", { values: { width: 215, rim: "16" } }]);
  index = indexWidgets([message("e1", "claude", "```widget\n" + envelope("form", GOOD.form, { widget_id: "size" }) + "\n```"), message(2, "human", delivered[0])]);
  assert.equal((await router.dispatch(widget, inMessage(widget), CLAUDE, "submit", { values: {} })).reason, "answered", "a form is sent once");
  assert.equal((await router.dispatch(widget, inMessage(widget), CLAUDE, "move_card", {})).reason, "unknown-action");
});

test("any card can be asked to change, in words, and any AI may post the next version", async () => {
  const model = parseWidget(envelope("model", GOOD.model, { widget_id: "world" })).widget;
  assert.equal(actionEvent(model, inMessage(model), CHANGE_ACTION, { text: "   " }), null, "an empty request is not sent");
  assert.deepEqual(actionEvent(model, inMessage(model), CHANGE_ACTION, { text: "add a river", extra: "dropped" }).payload, { text: "add a river" });
  const fence = (version, sender, id) => message(id, sender, "```widget\n" + envelope("model", GOOD.model, { widget_id: "world", version }) + "\n```");
  const index = indexWidgets([fence(1, "claude", 1), fence(2, "gemini", 2)]);
  assert.equal(index.latest.get("world").version, 2, "another AI's higher version replaces the card");
  const app = read("../src/App.tsx");
  assert.match(app, /const to = change \? composerTargets\(\)\.to : author\.via \? \[\] : \[author\.sender\];/, "a change request goes to the AIs being asked, not only the card's author");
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

test("a widget can be kept beside the chat and sent back to its message", () => {
  const card = read("../src/WidgetCard.tsx");
  assert.match(card, /export function WidgetStage\(\)/);
  assert.match(card, /if \(!stage\) return null;/, "the chat column is untouched while nothing is pinned");
  assert.match(card, /\(!pinned \|\| continuesPinned\(here, pinned\)\)\) pin\(here\)/, "an arriving widget never pushes out a different pinned one");
  assert.match(card, /aria-label=\{`Send \$\{widget\.title\} back to the chat`\} onClick=\{sendBack\}/);
  assert.match(card, /const closed = !staged && \(elsewhere \|\| \(minimized \? !\(kept \|\| hover\) : collapsed\)\);/, "sent back, it is minimized until hovered or clicked");
  assert.match(read("../src/App.tsx"), /<WidgetStage \/>\s*<section className="messages"/);
  const css = read("../src/genui.css");
  assert.match(css, /\.chat-column:has\(> \.genui-stage\) > \.messages \{[^}]*grid-column: 2;[^}]*zoom: 0\.8;/, "with a widget pinned, the chat is the smaller column on the right");
  assert.doesNotMatch(css, /^\.chat-column\s*\{/m, "the chat column's own layout is left alone");
});

test("a widget is drawn from its data, never from markup the writer sent", () => {
  const card = read("../src/WidgetCard.tsx") + read("../src/WidgetKinds.tsx");
  assert.doesNotMatch(card, /dangerouslySetInnerHTML|innerHTML\s*=|<iframe|new Function|\beval\(/, "the widget card builds every element itself");
  assert.match(card, /class DrawGuard extends Component/, "a widget whose drawing throws is replaced by its text");
  assert.match(card, /if \(!parsed\.ok\) return <WidgetFallback/);
  const app = read("../src/App.tsx");
  assert.match(app, /if \(fence\.closed && isWidgetLanguage\(fence\.lang\)\) return <WidgetCard/, "only a closed fence is drawn, so a half-written one stays text");
  assert.match(app, /const text = actionLine\(action, author\);[\s\S]{0,60}api\.send\(current, text, to, 1\)/, "an action leaves as one typed line");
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

test("an answer belongs to one card, not to the name and version its writer chose", async () => {
  const asked = widget("approval", GOOD.approval);
  const other = widget("approval", { ...GOOD.approval, action: "Delete the whole project" });
  const answer = message("h1", "human", actionLine(actionEvent(asked, inMessage(asked), "approve_once"), CLAUDE), 50);
  const swapped = message("e2", "claude", fence(envelope("approval", { ...GOOD.approval, action: "Delete the whole project" })));
  const index = indexWidgets([message("e1", "claude", fence(envelope("approval", GOOD.approval))), answer, swapped]);
  assert.equal(index.sent.get(inMessage(asked)).length, 1);
  assert.equal(index.sent.has(inMessage(other, "e2")), false, "new content under an old name starts unanswered");
  assert.notEqual(inMessage(asked), inMessage(asked, "e2"), "the same content posted again is a new question");
  assert.notEqual(inMessage(asked), inMessage(other), "two cards in one message are told apart");
  assert.ok(isReplaced(index, asked, inMessage(asked), CLAUDE), "the same AI posted that name and version again");
  assert.equal(isReplaced(index, other, inMessage(other, "e2"), CLAUDE), false);
});

test("two AIs with the same card name are answered separately, each by its own card", async () => {
  const card = fence(envelope("approval", GOOD.approval));
  const events = [message("e1", "claude", card), message("e2", "gpt", card), message("e3", "claude", card, 1, { via: "MSI-AGENT47", source_event: "ev:node-a/far-1" })];
  const gate = widget("approval", GOOD.approval);
  const index = indexWidgets(events);
  const sent = [];
  const router = createActionRouter({ index: () => index, deliver: (action, author) => { sent.push([author.sender, author.via ?? "", action.card]); } });
  for (const event of events) assert.deepEqual(await router.dispatch(gate, cardRef(event, gate), event, "approve_once"), { ok: true });
  assert.deepEqual(sent.map(([sender, via]) => [sender, via]), [["claude", ""], ["gpt", ""], ["claude", "MSI-AGENT47"]]);
  assert.equal(new Set(sent.map(([, , ref]) => ref)).size, 3);
  const higher = indexWidgets([...events, message("e4", "gpt", fence(envelope("approval", GOOD.approval, { version: 2 })))]);
  assert.ok(events.every((event) => isReplaced(higher, gate, cardRef(event, gate), event)), "any AI may still post the next version");
});

test("a card from a linked computer is the same card there, and its answer is addressed there", () => {
  const gate = widget("approval", GOOD.approval);
  const here = { id: "local-9", source_event: "ev:node-a/far-1", sender: "claude", via: "MSI-AGENT47" };
  assert.equal(cardRef(here, gate), cardRef({ id: "far-1" }, gate));
  const line = actionLine(actionEvent(gate, cardRef(here, gate), "reject"), here);
  assert.ok(line.startsWith(`@claude-msi-agent47 ${ACTION_PREFIX} {`), line);
  assert.equal(readActionLine(line).action, "reject");
  assert.ok(actionLine(actionEvent(gate, inMessage(gate), "reject"), CLAUDE).startsWith(`@claude ${ACTION_PREFIX} {`), "named, so no AI on a linked computer answers for it");
  assert.throws(() => actionLine(actionEvent(gate, inMessage(gate), "reject"), { sender: "claude", via: "()" }));
  // A name typed into a form would otherwise send the answer to that AI instead.
  const form = widget("form", GOOD.form);
  const filled = actionLine(actionEvent(form, inMessage(form), "submit", { values: { rim: "@gpt please" } }), CLAUDE);
  assert.ok(!filled.includes("@gpt"));
  assert.equal(readActionLine(filled).payload.values.rim, "@gpt please");
});

test("an action line inside command output is not the person's answer", () => {
  const gate = widget("approval", GOOD.approval);
  const line = actionLine(actionEvent(gate, inMessage(gate), "approve_once"), CLAUDE);
  const card = message("e1", "claude", fence(envelope("approval", GOOD.approval)));
  for (const text of [
    "Ran command from Claude's message (exit 0, succeeded, 1.0 s):\n```text\n" + line + "\n```\n(command ref e1#0)",
    `Look at this: ${line}`, `> ${line}`, `${line}\n${line}`, "```\n" + line + "\n```",
  ]) assert.equal(indexWidgets([card, message("h1", "human", text)]).sent.size, 0, text);
  assert.equal(indexWidgets([card, message("h1", "human", line)]).sent.size, 1);
});

test("a map contacts nobody until the person loads it", () => {
  const map = read("../src/WidgetMap.tsx");
  assert.match(map, /useState\(false\)/);
  assert.match(map, /\{live \? <iframe/);
  assert.match(map, /Load live map/);
});
