import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import {
  MAX_CHANGES_PER_MINUTE, addToDraft, aisForWindow, computerForWindow, createWindowBridge, createWindowLine, fromOpenAddress,
  readBridgeMessage,
  runningForWindow, taskChange, tasksForWindow,
} from "../src/window-bridge.mjs";

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
const board = { next: 3, tasks: [
  { id: 1, title: "Ship the installer", owner: "claude", status: "doing", priority: "high", by: "human", updated: 5 },
  { id: 2, title: "Write the notes", owner: null, status: "todo", by: "gpt", updated: 6 },
] };

function harness({ working = true } = {}) {
  const sent = [];
  const applied = [];
  const said = [];
  let asks = 0;
  let clock = 1_000;
  const state = { working, tasks: structuredClone(board.tasks) };
  const bridge = createWindowBridge({
    send: (message) => sent.push(message),
    sources: {
      tasks: () => tasksForWindow({ tasks: state.tasks }, (id) => id.toUpperCase()),
      ais: () => [{ id: "claude", name: "Claude", local: false, working: true, doing: "Building", since: 1, plan: null }],
      running: () => [],
      computer: () => ({ cpu: 40, memory: 60, cores: 8, memoryMb: 16000, freeMemoryMb: 6000, ais: {} }),
      applyTask: (op) => { if (op.task === "#99") throw new Error("No task #99."); applied.push(op); },
      say: (text) => said.push(text),
    },
    working: () => state.working,
    now: () => clock,
    onAsk: () => { asks += 1; },
  });
  return { bridge, sent, applied, said, state, asks: () => asks, advance: (ms) => { clock += ms; } };
}

test("only bridge messages are read, and only into the four requests", () => {
  assert.equal(readBridgeMessage("tasks"), null);
  assert.equal(readBridgeMessage({ ask: "tasks", id: 1 }), null, "no version: not for the bridge");
  assert.deepEqual(readBridgeMessage({ consilium: 1, id: 7, ask: "tasks" }), { kind: "ask", id: "7", topic: "tasks" });
  assert.equal(readBridgeMessage({ consilium: 1, id: 7, ask: "messages" }).kind, "invalid");
  assert.deepEqual(readBridgeMessage({ consilium: 1, watch: ["tasks", "files", "running"] }), { kind: "watch", topics: ["tasks", "running"] });
  assert.equal(readBridgeMessage({ consilium: 1, say: "x".repeat(5000) }).text.length, 2000);
  assert.equal(readBridgeMessage({ consilium: 1, say: "   " }), null);
});

test("a window can move and add tasks but cannot drop or merge them", () => {
  assert.deepEqual(taskChange({ op: "done", task: 12 }), { op: "done", task: "#12" });
  assert.deepEqual(taskChange({ op: "add", title: "  New\n thing  ", priority: "high", owner: "claude" }), { op: "add", title: "New thing", priority: "high" });
  assert.deepEqual(taskChange({ op: "block", task: "#3", note: "waiting" }), { op: "block", task: "#3", note: "waiting" });
  assert.deepEqual(taskChange({ op: "hand", task: "3", to: "gpt" }), { op: "hand", task: "#3", to: "gpt" });
  for (const refused of [{ op: "drop", task: "#3" }, { op: "merge", task: "#3", into: "#4" }, { op: "done", task: "three" }, { op: "add", title: "" }, { op: "priority", task: "#3", priority: "urgent" }, null]) {
    assert.equal(taskChange(refused), null, JSON.stringify(refused));
  }
  assert.equal(readBridgeMessage({ consilium: 1, id: "a", task: { op: "drop", task: "#1" } }).kind, "invalid");
});

test("what a window is given is built from named fields only", () => {
  const tasks = tasksForWindow({ tasks: [{ ...board.tasks[0], secret: "token", by: "human" }] }, () => "Claude");
  assert.deepEqual(Object.keys(tasks[0]).sort(), ["effort", "id", "note", "owner", "ownerName", "priority", "status", "title", "updated"]);
  assert.equal(tasks[0].ownerName, "Claude");
  const ais = aisForWindow(
    [{ id: "claude", name: "Claude", member: true, tool: "C:\\secret\\claude.exe" }, { id: "phi", name: "Phi", member: false }],
    { a: { agent: "claude", conversation: "c1", label: "Running tests", started_at: 9, progress: { completed: 2, total: 5 } }, b: { agent: "claude", conversation: "other", label: "Elsewhere", started_at: 1 } },
    "c1");
  assert.deepEqual(ais, [{ id: "claude", name: "Claude", local: false, working: true, doing: "Running tests", since: 9, plan: { done: 2, of: 5 } }]);
  assert.deepEqual(runningForWindow([{ id: "x", title: "Build", detail: "", state: "running", percent: 72, startedAt: 3 }, { id: "y", title: "Hidden", state: "running", hidden: true }], 10,
    (item) => ({ percent: item.percent, remainingMs: 600_000 })), [{ id: "x", title: "Build", detail: "", state: "running", percent: 72, secondsLeft: 600, startedAt: 3 }]);
  assert.deepEqual(computerForWindow({ cpu_percent: 41.6, memory_percent: 70.2, cores: 8, total_memory_mb: 16000, label: "busy", hardware_profile: "balanced" }),
    { cpu: 42, memory: 70, cores: 8, memoryMb: 16000, freeMemoryMb: null, ais: {} });
  assert.equal(computerForWindow(null), null);
});

test("nothing is read until the person allows the window, then what it asked for arrives", async () => {
  const { bridge, sent, asks } = harness();
  bridge.receive({ consilium: 1, id: 1, ask: "tasks" });
  bridge.receive({ consilium: 1, watch: ["computer"] });
  await flush();
  assert.deepEqual(sent, []);
  assert.equal(asks(), 1, "one question for the window, not one per request");
  bridge.allow();
  await flush();
  assert.equal(sent.length, 2);
  assert.equal(sent[0].id, "1");
  assert.equal(sent[0].data[0].title, "Ship the installer");
  assert.deepEqual(sent[1], { consilium: 1, topic: "computer", data: { cpu: 40, memory: 60, cores: 8, memoryMb: 16000, freeMemoryMb: 6000, ais: {} } });
});

test("a refused window is told so and gets nothing", async () => {
  const { bridge, sent } = harness();
  bridge.receive({ consilium: 1, id: 1, ask: "tasks" });
  bridge.refuse();
  await flush();
  assert.equal(sent.length, 1);
  assert.equal(sent[0].ok, false);
});

test("a watched topic is sent again only when it changed", async () => {
  const { bridge, sent, state } = harness();
  bridge.allow();
  bridge.receive({ consilium: 1, watch: ["tasks"] });
  await flush();
  bridge.tick();
  await flush();
  assert.equal(sent.length, 1);
  state.tasks[1].status = "doing";
  bridge.tick();
  await flush();
  assert.equal(sent.length, 2);
  assert.equal(sent[1].data[1].status, "doing");
});

test("a window changes a task or the message box only while the person is working in it", async () => {
  const { bridge, sent, applied, said, state } = harness({ working: false });
  bridge.allow();
  bridge.receive({ consilium: 1, id: "m", task: { op: "done", task: "#1" } });
  bridge.receive({ consilium: 1, say: "Claude, stop." });
  await flush();
  assert.deepEqual(applied, []);
  assert.deepEqual(said, []);
  assert.equal(sent[0].ok, false);
  state.working = true;
  bridge.receive({ consilium: 1, id: "m", task: { op: "done", task: "#1" } });
  bridge.receive({ consilium: 1, say: "Claude, stop." });
  bridge.receive({ consilium: 1, id: "n", task: { op: "done", task: "#99" } });
  await flush();
  assert.deepEqual(applied, [{ op: "done", task: "#1" }]);
  assert.deepEqual(said, ["Claude, stop."]);
  assert.deepEqual(sent.filter((message) => message.id === "m").at(-1), { consilium: 1, id: "m", ok: true });
  assert.equal(sent.find((message) => message.id === "n").error, "No task #99.");
});

test("a loop in a window's script stops at the per-minute limit", async () => {
  const { bridge, applied, sent, advance } = harness();
  bridge.allow();
  for (let i = 0; i < MAX_CHANGES_PER_MINUTE + 5; i += 1) bridge.receive({ consilium: 1, id: `a${i}`, task: { op: "add", title: `Task ${i}` } });
  await flush();
  assert.equal(applied.length, MAX_CHANGES_PER_MINUTE);
  assert.equal(sent.filter((message) => message.error === "Too many changes in a minute.").length, 5);
  advance(61_000);
  bridge.receive({ consilium: 1, id: "later", task: { op: "add", title: "Later" } });
  await flush();
  assert.equal(applied.length, MAX_CHANGES_PER_MINUTE + 1);
});

test("a window that loads again has to be allowed again", async () => {
  const { bridge, sent, asks } = harness();
  bridge.allow();
  bridge.receive({ consilium: 1, watch: ["tasks"] });
  await flush();
  bridge.reset();
  sent.length = 0;
  bridge.tick();
  bridge.receive({ consilium: 1, id: 2, ask: "tasks" });
  await flush();
  assert.deepEqual(sent, []);
  assert.equal(bridge.allowed, false);
  assert.equal(asks(), 1);
});

test("an answer still being read when the window moves on is dropped", async () => {
  const sent = [];
  let finish;
  const bridge = createWindowBridge({
    send: (message) => sent.push(message),
    sources: { tasks: () => new Promise((resolve) => { finish = resolve; }), applyTask: async () => {} },
  });
  bridge.allow();
  for (const request of [{ consilium: 1, id: 1, ask: "tasks" }, { consilium: 1, watch: ["tasks"] }]) {
    bridge.receive(request);
    bridge.reset();
    finish([{ id: 1 }]);
    await flush();
    bridge.allow();
  }
  bridge.receive({ consilium: 1, id: 2, task: { op: "done", task: "#1" } });
  bridge.reset();
  await flush();
  assert.deepEqual(sent, []);
});

test("a second document in the frame gets a line of its own and nothing of the first one's", async () => {
  const events = [];
  const line = createWindowLine({ onMessage: (data) => events.push(data), onAway: () => events.push("away") });
  const pages = [new MessageChannel(), new MessageChannel(), new MessageChannel()];
  const got = pages.map(() => []);
  pages.forEach((page, index) => { page.port1.onmessage = (event) => got[index].push(event.data); });
  const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
  try {
    line.connect(pages[0].port2, "a");
    pages[0].port1.postMessage("one");
    line.send("for one");
    await settle();
    pages[1].port1.postMessage("two");
    line.connect(pages[1].port2, "a");
    pages[0].port1.postMessage("late");
    line.send("for two");
    await settle();
    assert.deepEqual(events, ["one", "away", "two"]);
    assert.deepEqual(got.slice(0, 2), [["for one"], ["for two"]]);
    // An edit gives the frame a new address: the same window, so nothing is forgotten.
    line.connect(pages[2].port2, "b");
    assert.equal(events.filter((event) => event === "away").length, 1);
  } finally {
    line.close();
    pages.forEach((page) => { page.port1.close(); page.port2.close(); });
  }
});

test("a port is taken only from the version of the window that is meant to be open", () => {
  for (const base of ["consilium-workspace://localhost", "http://consilium-workspace.localhost"]) {
    const url = (revision) => `${base}/tok/my%20page.html?revision=${revision}`;
    assert.equal(fromOpenAddress(url(2), url(2)), true);
    assert.equal(fromOpenAddress(url(1), url(2)), false, "a page the old version went to");
  }
  assert.equal(fromOpenAddress("http://consilium-workspace.localhost/a%20b.html", "http://CONSILIUM-workspace.localhost/a b.html"), true, "one address, written two ways");
  for (const reported of [undefined, null, {}, "", "not an address"]) assert.equal(fromOpenAddress(reported, "http://consilium-workspace.localhost/a.html"), false);
  const frame = readFileSync(new URL("../src/WindowBridge.tsx", import.meta.url), "utf8");
  assert.ok(frame.indexOf("!fromOpenAddress(event.data.address, served.current)) return;") < frame.indexOf("line.connect("));
  assert.match(frame, /served\.current !== undefined && !fromOpenAddress/);
  const outer = readFileSync(new URL("../src-tauri/src/workspace_frame.html", import.meta.url), "utf8");
  assert.match(outer, /\{ consiliumPort: 1, address: location\.href \}/);
});

test("the bridge is attached only to project windows, and takes messages only from its own frame", () => {
  const frame = readFileSync(new URL("../src/WindowBridge.tsx", import.meta.url), "utf8");
  assert.match(frame, /event\.source !== frame\.current\?\.contentWindow\) return;/);
  assert.doesNotMatch(frame, /contentWindow\?*\.postMessage|onLoad/, "a page is reached only over its own port");
  assert.match(frame, /sandbox="allow-scripts"/);
  assert.doesNotMatch(frame, /allow-same-origin|allow-top-navigation|allow-popups/);
  const workspace = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
  assert.equal(workspace.match(/<BridgedFrame/g).length, 3);
  const web = readFileSync(new URL("../src/WorkspaceAddressPane.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(web, /BridgedFrame|window-bridge/);
});

test("the starters speak the bridge's protocol", () => {
  for (const name of ["task-board.html", "dashboard.html", "progress.html"]) {
    const page = readFileSync(new URL(`../docs/window-starters/${name}`, import.meta.url), "utf8");
    assert.match(page, /parent\.postMessage\(\{ consilium: 1, \.\.\.message \}, "\*"\)/, name);
    assert.match(page, /send\(\{ watch: \[/, name);
    assert.doesNotMatch(page, /fetch\(|XMLHttpRequest|https?:\/\//, `${name} needs no network`);
  }
});

test("text put in the message box keeps what the person had typed", () => {
  assert.equal(addToDraft("", "Claude, stop."), "Claude, stop.");
  assert.equal(addToDraft("  \n", "Claude, stop."), "Claude, stop.");
  assert.equal(addToDraft("Half a thought", "Claude, stop."), "Half a thought\nClaude, stop.");
  const once = addToDraft("Half a thought\n", "Claude, stop.");
  assert.equal(addToDraft(once, "Claude, stop."), once);
  assert.equal(addToDraft("Tell Claude, stop.", "Claude, stop."), "Tell Claude, stop.\nClaude, stop.");
});
