import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  ACTION_PREFIX, WIDGET_TYPES, actionEvent, actionLine, chartCsv, createActionRouter, indexWidgets,
  isWidgetLanguage, parseWidget, readActionLine, widgetFallback, widgetText,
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
const message = (id, sender, text, ts = 1) => ({ id, sender, kind: "message", text, ts });

const GOOD = {
  chart: { kind: "line", unit: "ms", series: [{ name: "p50", points: [[1, 20], [2, 24], [3, 19]] }] },
  diff: { subject: "README.md", changes: [{ id: "c1", heading: "Intro", before: "old line", after: "new line" }] },
  approval: { action: "Delete the build folder", risk: "high", command: "Remove-Item build -Recurse", rollback: "Rebuild takes 8 minutes" },
  tree: { nodes: [{ id: "root", label: "Release" }, { id: "a", parent: "root", label: "Build", owner: "Claude", status: "running" }] },
  diagram: { code: "graph TD; A-->B" },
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

test("a widget is drawn from its data, never from markup the writer sent", () => {
  const card = read("../src/WidgetCard.tsx");
  assert.doesNotMatch(card, /dangerouslySetInnerHTML|innerHTML\s*=|<iframe|new Function|\beval\(/, "the widget card builds every element itself");
  assert.match(card, /class DrawGuard extends Component/, "a widget whose drawing throws is replaced by its text");
  assert.match(card, /if \(!parsed\.ok\) return <WidgetFallback/);
  const app = read("../src/App.tsx");
  assert.match(app, /if \(fence\.closed && isWidgetLanguage\(fence\.lang\)\) return <WidgetCard/, "only a closed fence is drawn, so a half-written one stays text");
  assert.match(app, /api\.send\(current, actionLine\(action\), to, 1\)/, "an action leaves as one typed line");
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
