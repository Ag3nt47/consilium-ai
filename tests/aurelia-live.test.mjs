// Consilium's link against Aurelia's real scene bus, over a real socket.
//
// This needs the Aurelia repository and a Python that has its dependencies, so it is skipped
// unless both are named:
//
//   AURELIA_REPO=../Aurelia-HUD---Augmentation-Engine AURELIA_PYTHON=python3 npm test
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { createSceneLink } from "../src/aurelia-link.mjs";
import { actionFromAurelia, fromWire, indexScenes, parseScene, toWire, wireStoryline } from "../src/scene.mjs";

const { AURELIA_REPO, AURELIA_PYTHON } = process.env;
const live = Boolean(AURELIA_REPO && AURELIA_PYTHON && typeof WebSocket === "function");
const fixture = (name) => readFileSync(new URL(`./fixtures/aurelia-scene/${name}`, import.meta.url), "utf8");

// Aurelia's bus with a stand-in HUD plugged in: it prints what the HUD is shown, and answers a
// storyline that has choices the way a person hovering and clicking would.
const STAND_IN = `
import asyncio, json
from aurelia.spatial.wire_bus import SceneBus, open_peer

async def main():
    bus = await SceneBus().start()
    hud = await open_peer("hud", "aurelia-hud")
    print("READY", flush=True)
    try:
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

test("a scene from Consilium reaches Aurelia, and a click there comes back", { skip: !live && "set AURELIA_REPO and AURELIA_PYTHON to run", timeout: 30_000 }, async () => {
  const home = mkdtempSync(join(tmpdir(), "aurelia-live-"));
  const aurelia = spawn(AURELIA_PYTHON, ["-c", STAND_IN], { cwd: AURELIA_REPO, env: { ...process.env, AURELIA_HOME: home, PYTHONPATH: AURELIA_REPO } });
  const shown = [];
  let ready;
  const up = new Promise((resolve, reject) => { ready = resolve; aurelia.once("exit", (code) => reject(new Error(`Aurelia's bus stopped (${code}): ${errors}`))); });
  let errors = "";
  let buffer = "";
  aurelia.stderr.on("data", (chunk) => { errors += chunk; });
  aurelia.stdout.on("data", (chunk) => {
    buffer += chunk;
    for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
      const row = buffer.slice(0, end);
      buffer = buffer.slice(end + 1);
      if (row === "READY") ready(); else shown.push(JSON.parse(row));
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
    openSocket: (url) => new WebSocket(url),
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
    aurelia.removeAllListeners("exit");
    aurelia.kill();
    rmSync(home, { recursive: true, force: true });
  }
  assert.deepEqual(states.slice(0, 2), ["connecting", "ready+hud"]);
});
