// Consilium's link against Aurelia's real scene bus, over a real socket, and Consilium's cards
// on Aurelia's real HUD.
//
// The scene round trips need Aurelia's bus dependencies and Node with WebSocket headers.
// The card test also needs PySide6 to draw the HUD without a display.
//
//   AURELIA_REPO=../Aurelia-HUD---Augmentation-Engine AURELIA_PYTHON=python3 npm test
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { createSceneLink } from "../src/aurelia-link.mjs";
import { createCardHud } from "../src/card-hud.mjs";
import { cardStoryline } from "../src/card-scene.mjs";
import { actionEvent, actionLine, createActionRouter, indexWidgets, parseWidget } from "../src/genui.mjs";
import { actionFromAurelia, fromWire, indexScenes, parseScene, toWire, wireStoryline } from "../src/scene.mjs";

const { AURELIA_REPO, AURELIA_PYTHON } = process.env;
const live = Boolean(AURELIA_REPO && AURELIA_PYTHON && typeof WebSocket === "function");
const fixture = (name) => readFileSync(new URL(`./fixtures/aurelia-scene/${name}`, import.meta.url), "utf8");

// Aurelia's bus with a stand-in HUD plugged in: it prints what the HUD is shown, and answers a
// storyline that has choices the way a person hovering and clicking would.
const STAND_IN = `
import asyncio, json, sys
from aurelia.spatial.wire_bus import SceneBus, open_peer
from websockets.asyncio.client import connect
from websockets.exceptions import InvalidStatus

# The bus also accepts clients with no Origin. Observe what really arrived after
# Aurelia's own greeting so a client silently dropping the header cannot pass.
class ObservedBus(SceneBus):
    async def _greet(self, socket):
        peer = await super()._greet(socket)
        if peer and peer.role == "provider":
            print(json.dumps({"providerOrigins": socket.request.headers.get_all("Origin")}), flush=True)
        return peer

async def main():
    bus = await ObservedBus().start()
    try:
        # Check the configured development origin before sending any token.
        try:
            async with connect(bus.url, origin=sys.argv[1]):
                raise AssertionError("Aurelia accepted the development origin")
        except InvalidStatus as error:
            if error.response.status_code != 403:
                raise
        hud = await open_peer("hud", "aurelia-hud")
        print("READY", flush=True)
        while True:
            frame = await hud.receive()
            print(json.dumps(frame), flush=True)
            if frame["type"] == "SCENE_SPAWN" and any(w["component"] == "action_deck" for w in frame.get("windows", [])):
                story = frame["storyline_id"]
                await hud.send({"type": "SYNC_FOCUS", "storyline_id": story, "source_window": "win_metric", "focus_key": "09:10", "active": True, "lock": False})
                await hud.send({"type": "USER_ACTION", "storyline_id": story, "source_window": "win_actions", "action_id": "rollback"})
    finally:
        await bus.stop()

asyncio.run(main())
`;

for (const origin of [null, "tauri://localhost", "http://tauri.localhost"]) {
  test(`a scene from Consilium reaches Aurelia, and a click there comes back (${origin ?? "no Origin"})`,
    { skip: !live && "set AURELIA_REPO and AURELIA_PYTHON to run", timeout: 30_000 }, () => sceneRoundTrip(origin));
}

async function sceneRoundTrip(origin) {
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const devOrigin = new URL(config.build.devUrl).origin;
  const home = mkdtempSync(join(tmpdir(), "aurelia-live-"));
  const aurelia = spawn(AURELIA_PYTHON, ["-B", "-c", STAND_IN, devOrigin], { cwd: AURELIA_REPO, env: { ...process.env, AURELIA_HOME: home, PYTHONPATH: AURELIA_REPO } });
  const gone = new Promise((resolve) => aurelia.once("close", resolve));
  const shown = [];
  const origins = [];
  let ready;
  let errors = "";
  const up = new Promise((resolve, reject) => {
    ready = resolve;
    aurelia.once("error", reject);
    gone.then((code) => reject(new Error(`Aurelia's bus stopped (${code}): ${errors}`)));
  });
  let buffer = "";
  aurelia.stderr.on("data", (chunk) => { errors += chunk; });
  aurelia.stdout.setEncoding("utf8");
  aurelia.stdout.on("data", (chunk) => {
    buffer += chunk;
    for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
      const row = buffer.slice(0, end);
      buffer = buffer.slice(end + 1);
      if (row.trimEnd() === "READY") { ready(); continue; }
      const frame = JSON.parse(row);
      if (frame.providerOrigins) origins.push(frame.providerOrigins);
      else shown.push(frame);
    }
  });
  const until = async (done, what) => {
    for (let tries = 0; tries < 200; tries += 1) { if (done()) return; await new Promise((resolve) => setTimeout(resolve, 25)); }
    throw new Error(`timed out waiting for ${what}. ${errors}`);
  };
  const back = [];
  const states = [];
  const link = createSceneLink({
    // What the app's `aurelia_scene_bus` command does: read the file Aurelia wrote.
    readBus: async () => { try { const file = JSON.parse(readFileSync(join(home, "scene-bus.json"), "utf8")); return { url: file.url, token: file.token }; } catch { return null; } },
    openSocket: (url) => origin ? new WebSocket(url, { headers: { Origin: origin } }) : new WebSocket(url),
    onChange: (status) => states.push(`${status.state}${status.hud ? "+hud" : ""}`),
    onMessage: (frame) => back.push(frame),
  });
  try {
    await up;
    link.start();
    await until(() => link.status().state === "ready" && link.status().hud, "the greeting");

    const conversation = "conversation-7";
    const reply = { id: "e1", sender: "claude", kind: "message", ts: Date.now(), text: "Here.\n```scene\n" + fixture("scene-spawn.json") + "\n```" };
    const parsed = parseScene(fixture("scene-spawn.json"));
    assert.equal(parsed.ok, true);
    for (const message of parsed.messages) assert.equal(link.send(toWire(message, conversation)), true);

    await until(() => shown.length >= 1 && back.length >= 2, "the round trip");
    assert.deepEqual(origins, [origin ? [origin] : []], "Origin headers seen by Aurelia for the authenticated provider");
    const wireId = wireStoryline(conversation, "story_9042");
    assert.equal(shown[0].type, "SCENE_SPAWN");
    assert.equal(shown[0].storyline_id, wireId);
    assert.equal(shown[0].provider, "consilium", "Aurelia names the sender itself");
    assert.equal(shown[0].windows.length, 4);
    assert.deepEqual(back.map((frame) => frame.type), ["SYNC_FOCUS", "USER_ACTION"]);
    assert.equal(fromWire(back[0].storyline_id, conversation), "story_9042");
    const action = actionFromAurelia(back[1], conversation, indexScenes([reply]));
    assert.equal(action.author, "claude");
    assert.match(action.line, /^SCENE-ACTION: \{"action_id":"rollback","label":"Propose rollback","storyline_id":"story_9042"/);

    // What only Aurelia can judge is refused by Aurelia, with its reason.
    const twice = JSON.parse(fixture("invalid/duplicate-window.json"));
    assert.equal(parseScene(JSON.stringify(twice)).ok, true, "the shape is fine");
    link.send(toWire(twice, conversation));
    await until(() => back.length >= 3, "the refusal");
    assert.equal(back[2].type, "ERROR");
    assert.equal(back[2].code, "invalid_message");
    assert.ok(back[2].message.length > 10);

    link.send(toWire(JSON.parse(fixture("scene-resolve.json")), conversation));
    await until(() => shown.some((frame) => frame.type === "SCENE_RESOLVE"), "the resolve");
    assert.equal(shown.filter((frame) => frame.type === "SCENE_SPAWN").length, 1, "the refused scene was shown to nobody");
  } finally {
    link.stop();
    // The next origin reuses this port. Startup can fail before READY.
    if (aurelia.pid && aurelia.exitCode === null && aurelia.signalCode === null) aurelia.kill();
    await gone;
    rmSync(home, { recursive: true, force: true });
  }
  assert.deepEqual(states.slice(0, 2), ["connecting", "ready+hud"]);
}

// ---------------------------------------------------------------------------------------------
// Consilium's own cards on the real HUD.
//
// This is Aurelia's HUD itself, started the way `python -m aurelia.spatial` starts it (its scene
// manager and its wire client, which hosts the bus), drawn without a display. It takes orders
// on its standard input, one JSON object a line, and does each one the way a person would: it
// clicks in the card's own window. `story` says what the HUD is showing.
const REAL_HUD = `
import json, os, queue, sys, threading
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtCore import QPoint, QPointF, QRect, Qt, QTimer
from PySide6.QtTest import QTest
from PySide6.QtWidgets import QApplication
from aurelia.spatial import paths
from aurelia.spatial.journal import Journal
from aurelia.spatial.narrator import SilentVoice
from aurelia.spatial.scene_manager import SceneManager
from aurelia.spatial.wire_client import WireClient

app = QApplication([])
manager = SceneManager("aurelia", journal=Journal(enabled=False), voice=SilentVoice(), motion=False,
                       screen=QRect(0, 0, 1600, 900), pointer=lambda: QPoint(800, 400))
client = WireClient()
client.message.connect(manager.handle)
manager.outbound.connect(client.send)
client.start()

def say(value):
    print(json.dumps(value), flush=True)

def click(content, point):
    QTest.mouseClick(content, Qt.MouseButton.LeftButton, pos=QPointF(point).toPoint())

def scrolled(content, rect):
    return QPointF(rect.center().x() + content.view.left(), rect.center().y() + content.view.top() - content.scroll)

def do(order):
    story = manager.stories.get(order["storyline"])
    if order["do"] == "story":
        say({"story": None if story is None else {
            "state": story.state, "provider": story.scene.provider, "hypothesis": story.scene.hypothesis,
            "windows": [{"id": w.id, "component": w.component, "title": w.title, "version": w.version, "severity": w.severity,
                         "open": w.id in story.frames and w.id not in story.closed, "frame": id(story.frames.get(w.id))}
                        for w in story.scene.windows]}})
        return
    manager.director.stop()
    QTest.qWait(60)
    if order["do"] == "close":
        manager.close_window(order["storyline"], order["window"])
        say({"did": "close"})
        return
    content = story.frames[order["window"]].content
    if order["do"] == "vote":
        for option in order["options"]:
            click(content, content.regions[option].center())
        click(content, content.send.center())
    elif order["do"] == "approve":
        click(content, content.regions[order["answer"]].center())
    elif order["do"] == "review":
        for change in order["accept"]:
            click(content, scrolled(content, content.toggles[(change, "accept")]))
        for change in order["reject"]:
            click(content, scrolled(content, content.toggles[(change, "reject")]))
        click(content, content.buttons["send"].center())
    elif order["do"] == "fill":
        for field, value in order["values"].items():
            if field in content.ticks:
                content.ticks[field] = value
            elif hasattr(content.editors[field], "setPlainText"):
                content.editors[field].setPlainText(value)
            elif hasattr(content.editors[field], "setCurrentText"):
                content.editors[field].setCurrentText(value)
            else:
                content.editors[field].setText(value)
        click(content, content.send.center())
    say({"did": order["do"]})

orders = queue.Queue()
threading.Thread(target=lambda: [orders.put(line) for line in sys.stdin], daemon=True).start()

def turn():
    while not orders.empty():
        try:
            do(json.loads(orders.get()))
        except Exception as error:
            say({"failed": repr(error)})

timer = QTimer()
timer.timeout.connect(turn)
timer.start(20)
ready = QTimer()
ready.timeout.connect(lambda: (print("READY", flush=True), ready.stop()) if paths.read_bus_file() is not None and client.bus is not None else None)
ready.start(20)
app.exec()
`;

const fence = (value, lang = "widget") => "\`\`\`" + lang + "\n" + JSON.stringify(value) + "\n\`\`\`";
const envelope = (widget_id, type, version, title, data, more = {}) => ({ widget_id, type, version, title, lifecycle_state: "ready", source_run_id: "task-5034", data, ...more });

test("Consilium's cards open on the real HUD, update where they stand, and an answer there is the card's own line", { skip: !live && "set AURELIA_REPO and AURELIA_PYTHON to run", timeout: 60_000 }, async () => {
  const home = mkdtempSync(join(tmpdir(), "aurelia-live-"));
  const aurelia = spawn(AURELIA_PYTHON, ["-c", REAL_HUD], { cwd: AURELIA_REPO, env: { ...process.env, AURELIA_HOME: home, PYTHONPATH: AURELIA_REPO, PYTHONDONTWRITEBYTECODE: "1", QT_QPA_PLATFORM: "offscreen" } });
  let errors = "";
  let buffer = "";
  let ready;
  const said = [];
  const up = new Promise((resolve, reject) => { ready = resolve; aurelia.once("exit", (code) => reject(new Error(`Aurelia's HUD stopped (${code}): ${errors}`))); });
  aurelia.stderr.on("data", (chunk) => { errors += chunk; });
  aurelia.stdout.on("data", (chunk) => {
    buffer += chunk;
    for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
      const row = buffer.slice(0, end);
      buffer = buffer.slice(end + 1);
      if (row === "READY") ready(); else said.push(JSON.parse(row));
    }
  });
  const until = async (done, what) => {
    for (let tries = 0; tries < 240; tries += 1) { const found = await done(); if (found) return found; await new Promise((resolve) => setTimeout(resolve, 25)); }
    throw new Error(`timed out waiting for ${what}. ${errors}`);
  };
  /** Tells the HUD to do one thing and waits for it to say it has. */
  const order = async (what) => {
    const before = said.length;
    aurelia.stdin.write(`${JSON.stringify(what)}\n`);
    await until(() => said.length > before, `the HUD to ${what.do}`);
    const answer = said[said.length - 1];
    assert.equal(answer.failed, undefined, `the HUD could not ${what.do}: ${answer.failed}`);
    return answer;
  };

  const conversation = "conversation-7";
  const storyOf = (id) => wireStoryline(conversation, cardStoryline(id));
  const shownOnHud = async (id) => (await order({ do: "story", storyline: storyOf(id) })).story;
  const windowOnHud = async (id) => (await shownOnHud(id))?.windows.find((window) => window.id === id);

  // The conversation, as the app holds it: what the AIs wrote, and the person's own lines.
  let events = [];
  let clock = Date.now();
  const write = (sender, text) => { events = [...events, { id: `e${events.length + 1}`, sender, kind: "message", text, ts: (clock += 1000), conversation }]; };
  const card = (id, version) => { const parsed = parseWidget(indexWidgets(events).sources.get(`${id}@${version}`)); assert.equal(parsed.ok, true, parsed.error); return parsed.widget; };
  const lines = [];
  const stray = [];
  const REFUSED = { "unknown-action": "This widget cannot send that.", "not-ready": "This widget is not ready for an answer.", superseded: "A newer version of this widget is further down the chat. Answer that one.", answered: "This widget was already answered.", failed: "That could not be sent. Try again." };
  // The card's own router, the one a click on the card in the chat goes through (WidgetCard.tsx).
  const router = createActionRouter({ index: () => indexWidgets(events), deliver: (event) => { lines.push(actionLine(event)); write("human", actionLine(event)); } });
  let link;
  const hud = createCardHud({
    send: (message) => link.send(message),
    dispatch: async (_conversation, widget, action, payload) => { const result = await router.dispatch(widget, action, payload); return result.ok ? { ok: true } : { ok: false, reason: REFUSED[result.reason] }; },
  });
  link = createSceneLink({
    readBus: async () => { try { const file = JSON.parse(readFileSync(join(home, "scene-bus.json"), "utf8")); return { url: file.url, token: file.token }; } catch { return null; } },
    openSocket: (url) => new WebSocket(url),
    // As the app does (SceneChip.tsx): a message about one of the person's cards is the card's.
    onMessage: (frame) => { if (!hud.receive(frame)) stray.push(frame); },
  });

  try {
    await up;
    link.start();
    await until(() => link.status().state === "ready" && link.status().hud, "the greeting");

    // Six kinds of card, written the way an AI writes them.
    write("claude", [
      "Here is where we are.",
      fence(envelope("latency", "chart", 1, "Gateway latency", { kind: "line", unit: "ms", x_label: "Minute", y_label: "p95", categories: ["09:00", "09:05", "09:10", "09:15"], series: [{ name: "Live", values: [13, 15, 48, 52] }, { name: "Prev 7d", values: [12, 14, null, 12] }] })),
      fence(envelope("endpoints", "table", 1, "Slowest endpoints", { columns: ["Endpoint", "p95 ms"], rows: [["/thumb", 61], ["/render", 480]], caption: "Last hour" })),
      fence(envelope("store", "poll", 1, "Cache store", { question: "Which stores should we benchmark?", multiple: true, options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis", note: "Needs a server" }, { id: "disk", label: "On disk" }] })),
      fence(envelope("window", "form", 1, "Maintenance window", { intro: "When may we restart the gateway?", submit_label: "Book it", fields: [
        { id: "day", label: "Day", kind: "select", options: ["Today", "Tomorrow"], value: "Tomorrow" },
        { id: "hour", label: "Hour (UTC)", kind: "number", value: 22, required: true },
        { id: "notify", label: "Tell the on-call channel", kind: "checkbox", value: true },
        { id: "reason", label: "Reason", kind: "textarea" }] })),
      fence(envelope("edits", "diff", 1, "Proposed edits", { subject: "config/gateway.toml", changes: [
        { id: "ttl", heading: "Cache lifetime", before: "ttl = 60", after: "ttl = 300" },
        { id: "store", heading: "Store", before: 'store = "memory"', after: 'store = "redis"', note: "Needs the server" },
        { id: "warm", heading: "Warm-up", after: "warm = true" }] })),
      fence(envelope("gate", "approval", 3, "Restart the gateway", { action: "Restart the edge gateway on staging", risk: "medium", command: "systemctl restart edge-gateway", details: ["About 20 seconds of refused connections"], blast_radius: "Staging only", rollback: "It starts again by itself" })),
      fence(envelope("flow", "diagram", 1, "Request path", { code: "graph TD; Client-->Gateway-->Cache" })),
    ].join("\n\n"));

    const expected = { latency: ["chart", 1, "info"], endpoints: ["table", 1, "info"], store: ["poll", 1, "info"], window: ["form", 1, "info"], edits: ["diff", 1, "info"], gate: ["approval", 3, "warning"] };
    const frames = {};
    for (const [id, [component, version, severity]] of Object.entries(expected)) {
      assert.deepEqual(hud.show(conversation, card(id, version)), { ok: true }, id);
      const shown = await until(async () => { const window = await windowOnHud(id); return window?.open ? window : null; }, `${id} to open on the HUD`);
      assert.deepEqual([shown.component, shown.version, shown.severity], [component, version, severity], id);
      assert.equal((await shownOnHud(id)).provider, "consilium", "Aurelia names the sender itself");
      assert.deepEqual(hud.status(conversation, id), { on: true, version, note: "" }, id);
      frames[id] = shown.frame;
    }
    // A kind that is not carried is said so here, and nothing of it reaches Aurelia.
    assert.match(hud.show(conversation, card("flow", 1)).reason, /Mermaid/);
    assert.equal(await shownOnHud("flow"), null);

    // A newer version, written out whole and made by an edit, changes each card where it stands.
    write("gpt", fence(envelope("latency", "chart", 2, "Gateway latency, after the rollback", { kind: "line", unit: "ms", categories: ["09:00", "09:05", "09:10", "09:15", "09:20"], series: [{ name: "Live", values: [13, 15, 48, 52, 14] }] })));
    write("claude", fence({ widget_id: "endpoints", version: 2, set: { title: "Slowest endpoints, now", "data.rows[1]": ["/render", 95] } }, "widget-edit"));
    hud.sync(conversation, indexWidgets(events));
    for (const [id, title] of [["latency", "Gateway latency, after the rollback"], ["endpoints", "Slowest endpoints, now"]]) {
      const updated = await until(async () => { const window = await windowOnHud(id); return window?.version === 2 ? window : null; }, `${id} to take version 2`);
      assert.equal(updated.title, title);
      assert.equal(updated.frame, frames[id], `${id} is the same window, changed in place`);
      assert.deepEqual(hud.status(conversation, id), { on: true, version: 2, note: "" });
    }
    assert.equal((await shownOnHud("latency")).windows.length, 1, "still one window in the card's storyline");

    // The person answers on the HUD, by clicking in each card's window. What comes back is the
    // line a click on the same card in the chat sends.
    const chat = (id, version, action, payload) => actionLine(actionEvent(card(id, version), action, payload));
    const answered = async (count) => { await until(() => lines.length >= count, `answer ${count}`); return lines[count - 1]; };
    await order({ do: "vote", storyline: storyOf("store"), window: "store", options: ["disk", "mem"] });
    assert.equal(await answered(1), 'WIDGET-ACTION: {"action":"vote","payload":{"options":["mem","disk"]},"version":1,"widget_id":"store"}');
    assert.equal(lines[0], chat("store", 1, "vote", { options: ["mem", "disk"] }));

    await order({ do: "fill", storyline: storyOf("window"), window: "window", values: { day: "Today", hour: "23", notify: false, reason: "Quiet hour.\nNobody is deploying." } });
    assert.equal(await answered(2), 'WIDGET-ACTION: {"action":"submit","payload":{"values":{"day":"Today","hour":23,"notify":false,"reason":"Quiet hour.\\nNobody is deploying."}},"version":1,"widget_id":"window"}');
    assert.equal(lines[1], chat("window", 1, "submit", { values: { day: "Today", hour: 23, notify: false, reason: "Quiet hour.\nNobody is deploying." } }));

    await order({ do: "review", storyline: storyOf("edits"), window: "edits", accept: ["ttl", "warm"], reject: ["store"] });
    assert.equal(await answered(3), 'WIDGET-ACTION: {"action":"apply_changes","payload":{"accepted":["ttl","warm"],"rejected":["store"]},"version":1,"widget_id":"edits"}');
    assert.equal(lines[2], chat("edits", 1, "apply_changes", { accepted: ["ttl", "warm"], rejected: ["store"] }));

    // An approval answered on the HUD is one line of chat to the AI that asked. It approves and
    // runs nothing: no other message leaves Consilium because of it.
    await order({ do: "approve", storyline: storyOf("gate"), window: "gate", answer: "approve_once" });
    assert.equal(await answered(4), 'WIDGET-ACTION: {"action":"approve_once","payload":{},"version":3,"widget_id":"gate"}');
    assert.equal(lines[3], chat("gate", 3, "approve_once"));

    // Closing the window on the HUD ends the updates for that card.
    await order({ do: "close", storyline: storyOf("endpoints"), window: "endpoints" });
    await until(() => !hud.status(conversation, "endpoints").on, "the close to come back");
    assert.equal(hud.status(conversation, "endpoints").note, "Closed on the HUD.");
    write("claude", fence({ widget_id: "endpoints", version: 3, set: { title: "Slowest endpoints, later" } }, "widget-edit"));
    write("claude", fence({ widget_id: "latency", version: 3, set: { title: "Gateway latency, settled" } }, "widget-edit"));
    hud.sync(conversation, indexWidgets(events));
    // The chart, still open, takes its third version; by then the table's would have arrived too.
    await until(async () => (await windowOnHud("latency"))?.version === 3, "the chart's third version");
    const closed = await shownOnHud("endpoints");
    assert.ok(closed === null || closed.state !== "open", "the closed card did not come back");
    assert.ok(closed === null || closed.windows.every((window) => window.version === 2), "and was not sent a newer version");

    // Aurelia keeps six storylines open at once and holds a seventh in its dock, so the next
    // card is put up only now that one has been closed.
    // A newer version of this vote is in the chat but not yet on the HUD: an answer given in the
    // old one there is refused the way the card in the chat refuses it.
    write("claude", fence(envelope("pick", "poll", 1, "One store", { question: "Which one?", options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }] })));
    assert.equal(hud.show(conversation, card("pick", 1)).ok, true);
    await until(async () => (await windowOnHud("pick"))?.open, "the second vote to open");
    write("claude", fence(envelope("pick", "poll", 2, "One store, again", { question: "Which one, now that Redis is up?", options: [{ id: "mem", label: "In memory" }, { id: "redis", label: "Redis" }] })));
    await order({ do: "vote", storyline: storyOf("pick"), window: "pick", options: ["mem"] });
    await until(() => hud.status(conversation, "pick").note, "the refusal");
    assert.equal(hud.status(conversation, "pick").note, "An answer given on the HUD was not sent: A newer version of this widget is further down the chat. Answer that one.");
    assert.equal(lines.length, 4);
    // The newer one arrives in the same window, where the question can be answered again.
    hud.sync(conversation, indexWidgets(events));
    await until(async () => (await windowOnHud("pick"))?.version === 2, "the newer vote");
    await order({ do: "vote", storyline: storyOf("pick"), window: "pick", options: ["redis"] });
    assert.equal(await answered(5), 'WIDGET-ACTION: {"action":"vote","payload":{"options":["redis"]},"version":2,"widget_id":"pick"}');

    // Nothing Aurelia said was left over, and it refused nothing.
    assert.deepEqual(stray, []);
    for (const id of ["latency", "store", "window", "edits", "gate", "pick"]) assert.equal(hud.status(conversation, id).on, true, id);
  } finally {
    link.stop();
    aurelia.removeAllListeners("exit");
    const gone = new Promise((resolve) => aurelia.once("exit", resolve));
    aurelia.kill();
    await gone;
    rmSync(home, { recursive: true, force: true });
  }
});
