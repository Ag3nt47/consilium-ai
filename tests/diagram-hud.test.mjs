import assert from "node:assert/strict";
import test from "node:test";
import { createCardHud } from "../src/card-hud.mjs";
import { cardStoryline, cardWindow } from "../src/card-scene.mjs";
import { diagramPng, modelPng, snapshotScene } from "../src/diagram-hud.mjs";
import { parseWidget } from "../src/genui.mjs";
import { parseScene, wireStoryline } from "../src/scene.mjs";

const PNG = "data:image/png;base64,";
const pixel = PNG + "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=";
const { widget } = parseWidget(JSON.stringify({
  widget_id: "travel", title: "Itinerary", lifecycle_state: "ready", version: 1, source_run_id: "private-task",
  type: "diagram", data: { code: "graph TD; A-->B", caption: "private caption" },
}));
const wire = wireStoryline("trip", cardStoryline(widget.id));

test("a deliberate PNG snapshot is a quiet Scene v1 image with no source, caption text or interactive regions", () => {
  assert.equal(cardWindow(widget).ok, false, "Mermaid itself remains outside the card translation");
  const made = snapshotScene(widget, pixel);
  assert.equal(made.ok, true, made.reason);
  assert.equal(parseScene(JSON.stringify(made.scene)).ok, true);
  assert.deepEqual(made.scene, {
    type: "SCENE_SPAWN", storyline_id: "card.travel", ttl_seconds: null, briefing: { voice: "off" },
    windows: [{
      id: "travel", title: "Itinerary", version: 1, component: "image_canvas", severity: "info",
      payload: { image: pixel, alt: "Itinerary", caption: "Diagram snapshot · v1" },
    }],
  });
});

test("refuse other card types, invalid scenes, unavailable drawings and oversized or non-PNG inputs", () => {
  for (const changes of [{ type: "approval" }, { id: "invalid id" }, { state: "loading" }, { state: "error" }, { state: "stale" }, { data: null }]) {
    assert.equal(snapshotScene({ ...widget, ...changes }, pixel).ok, false);
  }
  for (const image of [null, "https://example.org/picture.png", "data:image/svg+xml,<svg/>", PNG + "A".repeat(44),
    pixel.slice(0, -4) + "!!!!", pixel.slice(0, -4) + "A".repeat(2_796_204)]) {
    assert.equal(snapshotScene(widget, image).ok, false);
  }
  for (const [offset, value] of [[16, 0], [16, 4097], [20, 4097]]) {
    const bytes = Buffer.from(pixel.slice(PNG.length), "base64");
    bytes.writeUInt32BE(value, offset);
    assert.equal(snapshotScene(widget, PNG + bytes.toString("base64")).ok, false);
  }
});

test("reject a missing drawing area and external resources before decoding any image", async () => {
  const svg = { viewBox: { baseVal: { width: 20, height: 10 } }, querySelector: () => null, querySelectorAll: () => [] };
  await assert.rejects(diagramPng({ viewBox: { baseVal: { width: 0, height: 10 } } }), /drawing area/);
  await assert.rejects(diagramPng({ ...svg, querySelector: () => ({ localName: "image" }) }), /self-contained/);
  for (const [localName, value] of [["href", "https://example.org"], ["onload", "x"], ["style", "fill:url(https://example.org)"]]) {
    await assert.rejects(diagramPng({ ...svg, attributes: [{ localName, value }] }), /self-contained/);
  }
});

test("only explicit sends update snapshots and the HUD cannot answer or point to a snapshot", async () => {
  const sent = [], actions = [];
  const hud = createCardHud({ send: (frame) => !!sent.push(frame), dispatch: (...args) => actions.push(args) });
  assert.equal(hud.showSnapshot("trip", widget, pixel).ok, true);
  assert.equal(sent[0].storyline_id, wire);
  assert.equal(hud.status("elsewhere", widget.id).on, false);
  const newer = { ...widget, version: 2 };
  hud.sync("trip", { latest: new Map([[widget.id, newer]]), sources: new Map() });
  assert.equal(hud.point("trip", widget.id, 1, "A", true), false);
  assert.equal(hud.receive({ type: "SYNC_FOCUS", storyline_id: wire, source_window: widget.id, focus_key: "A" }), true);
  assert.equal(hud.focused("trip", widget.id, 1), null);
  assert.equal(hud.receive({ type: "USER_ACTION", storyline_id: wire, source_window: widget.id, action_id: "approve_once", version: 1 }), true);
  await Promise.resolve();
  assert.deepEqual(actions, []);
  assert.deepEqual(hud.status("trip", widget.id), { on: true, version: 1, snapshot: true, note: "" });
  assert.equal(sent.length, 1);
  assert.equal(hud.showSnapshot("trip", newer, pixel).ok, true);
  assert.equal(hud.showSnapshot("trip", widget, pixel).ok, false, "a late render cannot replace a newer version");
  assert.equal(sent.length, 2);
  assert.equal(sent[1].storyline_id, wire);
  assert.equal(sent[1].windows[0].version, 2);
  hud.receive({ type: "WINDOW_CLOSED", storyline_id: wire, window_id: widget.id });
  assert.equal(hud.status("trip", widget.id).on, false);
});

test("offline sends, refusals and disconnects leave no snapshot to replay", () => {
  let online = false;
  const hud = createCardHud({ send: () => online, dispatch: assert.fail });
  assert.equal(hud.showSnapshot("trip", widget, pixel).ok, false);
  assert.equal(hud.status("trip", widget.id).on, false);
  online = true;
  hud.showSnapshot("trip", widget, pixel);
  hud.receive({ type: "ERROR", storyline_id: wire, code: "invalid_message", message: "Bad image" });
  assert.match(hud.status("trip", widget.id).note, /Bad image/);
  hud.showSnapshot("trip", widget, pixel);
  hud.reset();
  assert.equal(hud.status("trip", widget.id).on, false);
});

test("a model snapshot carries only a quiet PNG and identifiers, with no model or live actions", () => {
  const parsed = parseWidget(JSON.stringify({
    widget_id: "globe", type: "model", title: "World", lifecycle_state: "ready", version: 2, source_run_id: "private-task",
    data: { parts: [{ name: "private part", shape: "sphere", radius: 1 }], note: "private note" },
  }));
  assert.ok(parsed.ok, parsed.error);
  const card = parsed.widget;
  assert.equal(cardWindow(card).ok, false, "the live card contract stays unchanged");
  const sent = [];
  const hud = createCardHud({ send: (frame) => !!sent.push(frame), dispatch: assert.fail });
  for (const invalid of [{ state: "stale" }, { state: "loading" }, { state: "error" }, { data: null }, { data: { parts: [] } }, { type: "film" }]) {
    assert.equal(hud.showSnapshot("trip", { ...card, ...invalid }, pixel).ok, false);
  }
  assert.equal(hud.showSnapshot("trip", card, "https://example.org/frame.png").ok, false);
  assert.equal(hud.showSnapshot("trip", card, pixel + "A".repeat(2_796_204)).ok, false);
  assert.equal(sent.length, 0);
  assert.equal(hud.showSnapshot("trip", card, pixel).ok, true);
  const storyline_id = wireStoryline("trip", cardStoryline(card.id));
  assert.deepEqual(sent[0], {
    type: "SCENE_SPAWN", storyline_id, ttl_seconds: null, briefing: { voice: "off" },
    windows: [{
      id: "globe", title: "World", version: 2, component: "image_canvas", severity: "info",
      payload: { image: pixel, alt: "World", caption: "Model snapshot · v2" },
    }],
  });
  assert.ok(parseScene(JSON.stringify(sent[0])).ok);
  hud.sync("trip", { latest: new Map([[card.id, { version: 3 }]]), sources: new Map() });
  assert.equal(hud.point("trip", card.id, 2, "part", true), false);
  assert.equal(hud.showSnapshot("trip", { ...card, version: 1 }, pixel).ok, false);
  assert.equal(sent.length, 1);
});

test("model capture scales the rendered canvas down before encoding and retries oversized PNGs", () => {
  const frame = { width: 16_384, height: 1024 };
  const draws = [];
  const pen = {
    fillRect() {},
    drawImage(source, x, y, width, height) {
      assert.equal(source, frame);
      assert.equal(this.fillStyle, "#203040");
      draws.push([x, y, width, height]);
    },
  };
  const canvas = {
    getContext: () => pen,
    toDataURL: () => draws.length === 1 ? pixel + "A".repeat(2_796_204) : pixel,
  };
  assert.throws(() => modelPng({ width: 0, height: 80 }, "#203040"), /drawing area/);
  const before = globalThis.document;
  try {
    globalThis.document = { createElement: (kind) => { assert.equal(kind, "canvas"); return canvas; } };
    assert.equal(modelPng(frame, "#203040"), pixel);
    assert.deepEqual(draws, [[0, 0, 4096, 256], [0, 0, 2867, 179]]);
    assert.equal(frame.width, 16_384, "the live WebGL canvas keeps its resolution");
    canvas.toDataURL = () => "data:,";
    assert.throws(() => modelPng(frame, "#203040"), /too large/);
  } finally {
    if (before === undefined) delete globalThis.document;
    else globalThis.document = before;
  }
});
