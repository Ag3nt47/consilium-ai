// The seams that features stand on: the switches, the signals, the Control Room's tiles, the
// commands of Ctrl/Cmd+K, the search in Settings and the parts of the design kit that can be wrong.
import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import test from "node:test";
import { demoEngine, readFeatures, takeSwitch } from "../src/features/capability-list.mjs";
import { SIGNAL_EVENT, createSignalBus } from "../src/features/signal-bus.mjs";
import { STATES, STATIONS, countStates, memberState, nextBox, passes, searchScore, stationOfPane, tileState } from "../src/features/tiles.mjs";
import { mergeCommands, tileCommands } from "../src/features/palette.mjs";
import { findSettings } from "../src/features/settings-search.mjs";
import { nextSort, orderRows } from "../src/features/kit/table-order.mjs";
import { layoutGraph, nextNode } from "../src/features/kit/graph-layout.mjs";
import { factRows } from "../src/features/turn-facts/facts.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const app = read("../src/App.tsx");

test("a switch is on only when the engine says exactly that", () => {
  const list = readFeatures([
    { id: "a", on: true, title: "A", note: "n", pane: "tools", needs: "Git", widens_ai: true },
    { id: "b", on: "true", widens_ai: "yes" }, { id: "c", on: 1 }, { on: true }, null, { id: "a", on: false }, { id: "d" },
  ]);
  assert.deepEqual(list.map((entry) => [entry.id, entry.on]), [["a", true], ["b", false], ["c", false], ["d", false]]);
  assert.deepEqual(list[0], { id: "a", on: true, title: "A", note: "n", pane: "tools", needs: "Git", widens_ai: true });
  assert.equal(list[1].title, "b", "one without a title is shown by its id");
  assert.equal(list[1].widens_ai, false);
  for (const wrong of [null, undefined, {}, "x", 3]) assert.deepEqual(readFeatures(wrong), []);
});

test("the demo's switches start off, round-trip, and refuse a name that is not there", () => {
  const engine = demoEngine([{ id: "a", on: true, title: "A" }, { id: "b" }]);
  assert.deepEqual(engine.list().map((entry) => entry.on), [false, false]);
  assert.deepEqual(engine.set("a", true).map((entry) => entry.on), [true, false]);
  assert.deepEqual(engine.list().map((entry) => entry.on), [true, false]);
  assert.equal(engine.set("a", "yes")[0].on, false);
  assert.throws(() => engine.set("nothing", true), /no switch called nothing/);
});

test("two switches turned at once are both shown as the engine has them, in whatever order it answers", () => {
  const list = (a, b) => readFeatures([{ id: "a", on: a }, { id: "b", on: b }]);
  // The engine saved a, then b; the answer about a, from before b was saved, arrives last.
  const shown = takeSwitch(takeSwitch(list(false, false), "b", list(true, true)), "a", list(true, false));
  assert.deepEqual(shown.map((entry) => entry.on), [true, true]);
  assert.deepEqual(takeSwitch(shown, "gone", []), shown);
  assert.match(read("../src/features/capabilities.ts"), /change\(\{ list: takeSwitch\(store\.list, id, answer\)[^\n]*\n[^\n]*\n\s*void readCapabilities\(\)/);
});

test("the front end speaks the engine's own names for the switches and the signal", () => {
  assert.equal(SIGNAL_EVENT, "consilium://signal");
  const store = read("../src/features/capabilities.ts");
  assert.match(store, /command<object, unknown>\("features_list"/);
  assert.match(store, /command<\{ id: string; on: boolean \}, unknown>\("features_set"/);
  assert.match(store, /onSignal\("features"/, "a switch turned elsewhere is read again");
  assert.doesNotMatch(store, /localStorage/, "the window never remembers a switch by itself");
});

test("a signal reaches everyone who asked for its topic, and one bad listener stops nobody", () => {
  const bus = createSignalBus(), heard = [];
  const stop = bus.on("jobs/done", (payload) => heard.push(["exact", payload]));
  bus.on("jobs/*", (payload, topic) => heard.push([topic, payload]));
  bus.on("jobs/done", () => { throw new Error("broken"); });
  const told = console.error;
  const errors = [];
  console.error = (...words) => errors.push(words[0]);
  try { assert.equal(bus.deliver({ topic: "jobs/done", payload: 1 }), 3); } finally { console.error = told; }
  assert.equal(errors.length, 1);
  assert.deepEqual(heard, [["exact", 1], ["jobs/done", 1]]);
  stop();
  stop();
  assert.equal(bus.deliver({ topic: "jobs/start", payload: 2 }), 1);
  assert.equal(bus.deliver({ topic: "jobs", payload: 3 }), 0);
  assert.equal(bus.deliver({ topic: "jobsmith/x" }), 0);
  for (const wrong of [null, {}, { topic: 4 }, "jobs/done"]) assert.equal(bus.deliver(wrong), 0);
});

test("a tile shows what is true: off wins, then the feature's own word, then on", () => {
  const working = { kind: "working", text: "3 of 8" };
  assert.deepEqual(tileState({ capability: { on: false }, reported: working }), { kind: "off", text: "Off" });
  assert.deepEqual(tileState({ capability: { on: false, known: false } }), { kind: "off", text: "Not in this version" });
  assert.deepEqual(tileState({ capability: { on: true }, reported: working, own: { kind: "ready" } }), working);
  assert.deepEqual(tileState({ capability: { on: true } }), { kind: "on", text: "On" });
  assert.deepEqual(tileState({ capability: { on: false, saving: true } }), { kind: "working", text: "Switching on" });
  assert.deepEqual(tileState({ own: { kind: "needs", text: " " } }), { kind: "needs", text: "Needs you" });
  assert.deepEqual(tileState({ own: { kind: "constructor" } }), { kind: "ready", text: "Ready" });
  assert.deepEqual(tileState({}), { kind: "ready", text: "Ready" });
});

test("a failure is counted among what needs the person", () => {
  const states = [{ kind: "failed" }, { kind: "needs" }, { kind: "on" }, { kind: "ready" }];
  assert.deepEqual(countStates(states), { all: 4, needs: 2, working: 0, on: 1, off: 0, ready: 1 });
  assert.equal(passes("needs", states[0]), true);
  assert.equal(passes("on", states[0]), false);
  assert.equal(passes("all", states[3]), true);
  assert.deepEqual(Object.keys(STATES), ["failed", "needs", "working", "on", "off", "ready"]);
});

test("a switch nobody drew stands in the station of its pane", () => {
  const known = new Set(STATIONS.map((station) => station.id));
  for (const pane of ["appearance", "access", "council", "tools", "voice-packs", "model-packs", "connections", "application"]) assert.ok(known.has(stationOfPane(pane)), pane);
  assert.equal(stationOfPane("access"), "guard");
  assert.equal(stationOfPane("toString"), "app");
});

test("typing finds a tile by its name first, then by other words for it", () => {
  const search = { title: "Search by meaning", keywords: "semantic vector", note: "Finds similar messages." };
  assert.ok(searchScore("search", search) > searchScore("meaning", search));
  assert.ok(searchScore("meaning", search) > searchScore("vector", search));
  assert.ok(searchScore("vector", search) > searchScore("similar", search));
  assert.equal(searchScore("search banana", search), 0, "every word has to be somewhere");
  assert.equal(searchScore("  ", search), 1);
  assert.ok(searchScore("Séman", search) > 0, "accents and capitals do not matter");
});

test("the arrow keys go where the eye expects on a board of uneven rows", () => {
  // Three boxes, then a row of two that begins further right, as a second station would.
  const boxes = [[0, 0], [100, 0], [200, 0], [100, 60], [200, 60]].map(([left, top]) => ({ left, top, width: 100, height: 50 }));
  assert.equal(nextBox("ArrowRight", 2, boxes), 3);
  assert.equal(nextBox("ArrowRight", 4, boxes), -1);
  assert.equal(nextBox("ArrowLeft", 0, boxes), -1);
  assert.equal(nextBox("ArrowDown", 2, boxes), 4);
  assert.equal(nextBox("ArrowDown", 0, boxes), 3);
  assert.equal(nextBox("ArrowUp", 4, boxes), 2);
  assert.equal(nextBox("ArrowUp", 1, boxes), -1);
  assert.deepEqual([nextBox("Home", 3, boxes), nextBox("End", 0, boxes)], [0, 4]);
  assert.equal(nextBox("ArrowDown", -1, boxes), 0);
  assert.equal(nextBox("ArrowDown", 0, []), -1);
  assert.equal(nextBox("Enter", 0, boxes), -1);
});

test("the strip of AIs says who answers, who cannot, and what is left", () => {
  const agent = { id: "a", available: true, path: "x", usage: { remaining_percent: 40, overall: { remaining_percent: 25 } } };
  assert.deepEqual(memberState(agent, ["a"], 0), { kind: "working", text: "Answering", left: 25 });
  assert.deepEqual(memberState(agent, [], 0), { kind: "ready", text: "Ready", left: 25 });
  assert.equal(memberState({ ...agent, usage: { remaining_percent: 0, overall: null } }, [], 0).text, "Out of usage");
  assert.equal(memberState({ ...agent, benched_until: 100 }, [], 50).kind, "failed");
  assert.equal(memberState({ ...agent, benched_until: 100 }, [], 150).kind, "ready");
  assert.equal(memberState({ ...agent, available: false }, [], 0).text, "Sign in");
  assert.equal(memberState({ ...agent, available: false, path: null }, [], 0).text, "Not installed");
  assert.deepEqual(memberState({ id: "b", available: true, path: null, local_power: "off", usage: null }, [], 0), { kind: "off", text: "Off", left: null });
  assert.equal(memberState({ id: "b", available: true, path: null, local_power: "starting" }, [], 0).text, "Starting");
});

test("the features' commands join the window's, and each id is offered once", () => {
  const command = (id) => ({ id, name: id, run() {} });
  const own = [command("new-chat"), command("search")], room = [command("control-room")];
  assert.deepEqual(mergeCommands(own, room, [command("search"), command("ledger")]).map((one) => one.id), ["new-chat", "control-room", "search", "ledger"]);
  assert.equal(mergeCommands(own, room, [command("search")])[2], own[1], "the window's own wins");
  const opened = [];
  const commands = tileCommands([{ id: "a", title: "A", note: "n", panel: "a" }, { id: "b", title: "B", note: "" }, { id: "c", title: "C", note: "", open() {} }], (tile) => opened.push(tile.id));
  assert.deepEqual(commands.map((one) => one.id), ["a", "c"], "a tile that opens nothing gives no command");
  commands[0].run();
  assert.deepEqual(opened, ["a"]);
});

test("Settings is searched by labels and by the sentences that explain them", () => {
  const place = (pane, label, more = "") => ({ pane, paneTitle: pane, label, more });
  const places = [place("Tools", "Tools"), place("Tools", "Terminal command", "Type consilium in a terminal."), place("Tools", "Skills"), place("Council", "Local thinking", "Models think before they answer."), place("Council", "Local thinking")];
  assert.deepEqual(findSettings("terminal", places).map((one) => one.label), ["Terminal command"]);
  assert.deepEqual(findSettings("think", places).map((one) => one.label), ["Local thinking"], "the same label in a pane stands once");
  assert.deepEqual(findSettings("tools skills", places).map((one) => one.label), ["Skills"], "the pane's name narrows it");
  assert.deepEqual(findSettings("tools", places).map((one) => one.label), ["Tools"], "a pane's name alone does not list all of it");
  assert.deepEqual(findSettings("nothing", places), []);
});

test("a table sorts numbers as numbers and keeps what is missing at the end", () => {
  const rows = [{ v: 10 }, { v: null }, { v: 9 }, { v: 0 }];
  const sorted = (direction) => orderRows(rows, (row) => row.v, direction).map((row) => row.v);
  assert.deepEqual(sorted("ascending"), [0, 9, 10, null]);
  assert.deepEqual(sorted("descending"), [10, 9, 0, null]);
  assert.deepEqual(orderRows(["b 10", "B 9", ""], (row) => row, "ascending"), ["B 9", "b 10", ""]);
  assert.deepEqual(nextSort(null, "a"), { column: "a", direction: "ascending" });
  assert.deepEqual(nextSort({ column: "a", direction: "ascending" }, "a"), { column: "a", direction: "descending" });
  assert.deepEqual(nextSort({ column: "a", direction: "ascending" }, "b"), { column: "b", direction: "ascending" });
});

test("a graph is laid out along its arrows, even in a circle, and its boxes never overlap", () => {
  const nodes = ["a", "b", "c", "d", "e"].map((id) => ({ id }));
  const laid = layoutGraph(nodes, [{ from: "a", to: "b" }, { from: "a", to: "c" }, { from: "b", to: "d" }, { from: "c", to: "d" }, { from: "d", to: "a" }, { from: "a", to: "gone" }, { from: "e", to: "e" }]);
  const rank = Object.fromEntries(laid.nodes.map((node) => [node.id, node.rank]));
  assert.deepEqual(rank, { a: 0, b: 1, c: 1, d: 2, e: 0 });
  assert.equal(laid.edges.length, 5, "an arrow to nothing and one to itself are left out");
  assert.equal(laid.edges.find((edge) => edge.from === "d").back, true);
  for (const one of laid.nodes) {
    assert.ok(one.x >= 0 && one.y >= 0 && one.x + one.width <= laid.width && one.y + one.height <= laid.height, one.id);
    for (const other of laid.nodes) if (one !== other) assert.ok(one.x !== other.x || Math.abs(one.y - other.y) >= one.height, `${one.id} and ${other.id}`);
  }
  assert.deepEqual(layoutGraph(nodes, []), layoutGraph(nodes, []));
  assert.equal(layoutGraph([], []).nodes.length, 0);
  assert.equal(nextNode("ArrowRight", "b", laid), "d");
  assert.equal(nextNode("ArrowLeft", "c", laid), "a");
  assert.equal(nextNode("ArrowLeft", "a", laid), null);
  const long = Array.from({ length: 3000 }, (_, index) => ({ id: `n${index}` }));
  assert.equal(layoutGraph(long, long.slice(1).map((node, index) => ({ from: `n${index}`, to: node.id }))).nodes.at(-1).rank, 2999);
});

test("the facts add up by AI, and tokens nobody reported are not called zero", () => {
  const rows = factRows([
    { ts: 5, kind: "answer", fields: { agent: "a", input_tokens: 10, output_tokens: 5 } }, { ts: 9, kind: "answer", fields: { agent: "a", chars: 4 } },
    { ts: 7, kind: "answer", fields: { agent: "b" } }, { ts: 8, kind: "stand_in", fields: { failed: "a", agent: "b" } }, { ts: 8, kind: "another", fields: { agent: "c" } }, { ts: 1, kind: "answer", fields: {} },
  ], (id) => id.toUpperCase());
  assert.deepEqual(rows, [
    { id: "a", name: "A", answers: 2, tokens: 15, stoodIn: 0, failed: 1, last: 9 }, { id: "b", name: "B", answers: 1, tokens: null, stoodIn: 1, failed: 0, last: 7 },
  ]);
});

test("each theme has every colour of the kit, and all of them can be read", () => {
  const css = read("../src/features/kit/kit.css");
  const block = (selector) => Object.fromEntries([...css.slice(css.indexOf(`${selector} {`)).split("\n}")[0].matchAll(/(--k-[\w-]+):\s*([^;]+);/g)].map((found) => [found[1], found[2]]));
  const base = block(":root");
  for (const group of ["--k-1", "--k-type-1", "--k-fast", "--k-move", "--k-arrive", "--k-ease", "--k-lift-1", "--k-lift-2", "--k-lift-3", "--k-corner"]) assert.ok(base[group], group);
  const light = (hex) => {
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a, b) => { const [low, high] = [light(a), light(b)].sort((x, y) => x - y); return (high + 0.05) / (low + 0.05); };
  const themes = ["glass", "netrunner", "retro84"].map((name) => [name, block(`[data-theme="${name}"]`)]);
  for (const [name, own] of [...themes, ["another theme", base]]) {
    for (const surface of ["--k-well", "--k-surface", "--k-raised"]) {
      for (const words of ["--k-dim", "--k-good", "--k-busy", "--k-info", "--k-warn", "--k-bad", "--k-off"]) {
        assert.match(own[words] ?? "", /^#[0-9a-f]{6}$/, `${name} has its own ${words}`);
        assert.ok(contrast(own[words], own[surface]) >= 4.5, `${name}: ${words} on ${surface} is ${contrast(own[words], own[surface]).toFixed(2)}`);
      }
      assert.ok(contrast(own["--k-edge"], own[surface]) >= 3, `${name}: the edge of a control on ${surface} is ${contrast(own["--k-edge"], own[surface]).toFixed(2)}`);
    }
  }
});

test("the features' styles leave the window's own tokens alone and respect a wish for less motion", () => {
  const files = ["kit/kit.css", "control-room/control-room.css", "settings-nav.css"];
  for (const file of files) {
    const css = read(`../src/features/${file}`);
    assert.doesNotMatch(css, /^\s*--(?!k-|tone|who)[\w-]+\s*:/m, `${file} sets no token of styles.css`);
    for (const { index } of css.matchAll(/animation:(?! none)/g)) {
      const line = css.slice(css.lastIndexOf("\n", index) + 1, index);
      assert.match(line, /data-effects="on"/, `${file}: ${line.trim()} moves only with effects on`);
    }
    for (const { 1: size } of css.matchAll(/font(?:-size)?:[^;]*?(\d+(?:\.\d+)?)px/g)) assert.ok(Number(size) >= 11, `${file} has words of ${size}px`);
  }
  assert.match(app, /import "\.\/styles\.css";/);
  assert.ok(app.indexOf('from "./features/Slots"') < app.indexOf('import "./styles.css"'), "styles.css keeps the last word");
});

test("App.tsx has each place where features appear, once", () => {
  for (const name of ["sidebar-attention", "sidebar-foot", "council-links", "topbar-status", "topbar-tools", "composer-actions", "usage-actions"]) {
    assert.equal(app.split(`<FeatureSlot name="${name}" />`).length, 2, name);
  }
  for (const pane of ["appearance", "access", "council", "tools", "voice-packs", "model-packs", "connections", "application"]) {
    assert.equal(app.split(`<FeatureSettings pane="${pane}" />`).length, 2, pane);
    const from = app.indexOf(`aria-labelledby="settings-${pane}"`), part = app.slice(from, app.indexOf('<section className="settings-pane"', from) + 1 || undefined);
    assert.ok(part.includes(`<FeatureSettings pane="${pane}" />`), `the parts for ${pane} are drawn in that pane`);
  }
  for (const once of ["<FeaturePanels />", "<FeatureDrawers />", "<FeatureSettingsPanes />", "<SettingsNav ", "useFeatureHub({"]) assert.equal(app.split(once).length, 2, once);
});

test("every feature is found by its folder and names itself after it", () => {
  const folder = new URL("../src/features/", import.meta.url);
  const all = readdirSync(folder, { withFileTypes: true }).filter((entry) => entry.isDirectory() && existsSync(new URL(`${entry.name}/feature.tsx`, folder))).map((entry) => entry.name);
  assert.ok(all.includes("control-room") && all.includes("core") && all.includes("turn-facts"));
  const tiles = [], panels = [];
  for (const name of all) {
    const text = read(`../src/features/${name}/feature.tsx`);
    assert.match(text, /export default defineFeature\(\{/, name);
    assert.equal(/\n  id: "([^"]+)"/.exec(text)?.[1], name);
    assert.doesNotMatch(text, /from "\.\.\/all"/, `${name} would be read before it exists`);
    tiles.push(...[...text.matchAll(/id: "([\w-]+)", station:/g)].map((found) => found[1]));
    panels.push(...[...text.matchAll(/\n  (?:panels|drawers): \{([^}]*)\}/g)].flatMap((found) => [...found[1].matchAll(/(?:^|,)\s*"?([\w-]+)"?:/g)].map((one) => one[1])));
    for (const [, station] of text.matchAll(/station: "(\w+)"/g)) assert.ok(STATIONS.some((one) => one.id === station), `${name}: ${station}`);
  }
  assert.equal(new Set(tiles).size, tiles.length, "no two tiles share an id");
  assert.equal(new Set(panels).size, panels.length, "no two panels share a name");
});

test("what the front end says about a switch is what the engine has", () => {
  const folder = new URL("../src/features/", import.meta.url);
  const engine = new Map([...read("../src-tauri/src/features.rs").split("pub const FLAGS")[1].split("\n];")[0]
    .matchAll(/Flag \{\s*id: "(\w+)",\s*title: "((?:[^"\\]|\\.)*)",\s*note: "((?:[^"\\]|\\.)*)",\s*pane: "([\w-]+)",\s*needs: "((?:[^"\\]|\\.)*)",\s*widens_ai: (true|false),?\s*\}/g)]
    .map(([, id, title, note, pane, needs, widens]) => [id, { title, note, pane, needs, widens }]));
  assert.ok(engine.has("turn_facts"));
  for (const name of readdirSync(folder).filter((one) => existsSync(new URL(`${one}/feature.tsx`, folder)))) {
    const text = read(`../src/features/${name}/feature.tsx`);
    for (const [, id] of text.matchAll(/\bcapability: "(\w+)"/g)) assert.ok(engine.has(id), `${name}: the engine has no switch ${id}, so its tile would stay off for ever`);
    const demo = /\n  capabilities: \[([\s\S]*?)\n  \]/.exec(text)?.[1] ?? "";
    for (const [entry, id] of demo.matchAll(/\{[^{}]*?\bid: "(\w+)"[^{}]*\}/g)) {
      const own = engine.get(id);
      assert.ok(own, `${name}: the engine has no switch ${id}`);
      const says = (field) => new RegExp(`\\b${field}: "((?:[^"\\\\]|\\\\.)*)"`).exec(entry)?.[1];
      for (const field of ["title", "note", "pane", "needs"]) assert.equal(says(field), own[field], `${name}: ${id}.${field}`);
      assert.equal(/widens_ai: (true|false)/.exec(entry)?.[1], own.widens, `${name}: ${id} must say in the demo too whether it widens what the AIs may do`);
    }
  }
});

test("every switch has a tile of its own, so none drifts to the end of a station it does not belong in", () => {
  const folder = new URL("../src/features/", import.meta.url);
  const all = readdirSync(folder).filter((one) => existsSync(new URL(`${one}/feature.tsx`, folder))).map((one) => read(`../src/features/${one}/feature.tsx`)).join("\n");
  const ids = [...read("../src-tauri/src/features.rs").split("pub const FLAGS")[1].split("\n];")[0].matchAll(/Flag \{\s*id: "(\w+)"[\s\S]*?pane: "([\w-]+)"/g)];
  assert.ok(ids.length > 40);
  // The panes "appearance" and "application" lead to the station App, where such a switch belongs.
  const alone = ids.filter(([, id, pane]) => !["appearance", "application"].includes(pane) && !all.includes(`capability: "${id}"`)).map(([, id]) => id);
  assert.deepEqual(alone, []);
});

test("a feature that throws is kept away from the rest of the window", () => {
  const slots = read("../src/features/Slots.tsx"), hub = read("../src/features/hub.ts");
  for (const part of ["<entry.render ", "<Part ctx", "<Panel ctx"]) {
    for (const before of slots.split(part).slice(0, -1)) assert.match(before.slice(-260), /<FeatureGuard [^\n]*(?:\n\s*)?$/, `${part}...> stands in a guard`);
  }
  assert.doesNotMatch(slots, /filter\(\(entry\) => entry\.when/);
  assert.match(hub, /attempt\(`Starting /);
  assert.match(read("../src/features/control-room/room-tiles.ts"), /attempt\([^\n]*tile\.state\?\.\(ctx\)/);
});

test("a tile of the core runs a command or opens a window that App.tsx has", () => {
  const text = read("../src/features/core/feature.tsx");
  const commands = new Set([...app.matchAll(/\{ id: "([\w-]+)", name:/g)].map((found) => found[1]));
  const openers = /openers: \{([\s\S]*?)\n    \}/.exec(app)[1];
  const used = [...text.matchAll(/run\("([\w-]+)"\)/g)].map((found) => found[1]);
  assert.ok(used.length > 15);
  for (const id of used) assert.ok(commands.has(id) || openers.includes(`${id}"`) || openers.includes(`${id}:`), id);
});
