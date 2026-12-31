import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createDrawingLoop } from "../src/drawing-loop.mjs";

const read = (name) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");

function view(everyMs) {
  const state = { asked: null, moving: false, drawn: 0, now: 0 };
  const loop = createDrawingLoop({
    move: () => state.moving, render: () => { state.drawn += 1; }, everyMs,
    request: (step) => { state.asked = step; return 7; }, cancel: () => { state.asked = null; },
  });
  /** One frame of the screen, 16 ms later. */
  const frame = () => { state.now += 16; const step = state.asked; state.asked = null; step?.(state.now); };
  return { state, loop, frames: (count) => { for (let i = 0; i < count; i++) frame(); } };
}

test("a 3D view draws once, then only while it moves or is asked to", () => {
  const { state, loop, frames } = view();
  loop.show(true);
  frames(10);
  assert.equal(state.drawn, 1);
  state.moving = true;
  frames(5);
  assert.equal(state.drawn, 6);
  state.moving = false;
  loop.redraw();
  frames(5);
  assert.equal(state.drawn, 7);
});

test("a view that is put away asks for no frames, and draws again when it is back", () => {
  const { state, loop, frames } = view();
  loop.show(true);
  frames(3);
  loop.show(false);
  assert.equal(state.asked, null);
  frames(3);
  assert.equal(state.drawn, 1);
  loop.show(true);
  loop.show(true);
  frames(3);
  assert.equal(state.drawn, 2);
  loop.stop();
  assert.equal(state.asked, null);
});

test("Eco takes fewer steps", () => {
  const { state, loop, frames } = view(180);
  state.moving = true;
  loop.show(true);
  frames(60); // 960 ms
  assert.ok(state.drawn >= 5 && state.drawn <= 6, String(state.drawn));
});

test("the workspace model stops with its pane and gives its graphics context back", () => {
  const model = read("WorkspaceModel.tsx");
  assert.match(model, /renderer\.dispose\(\); renderer\.forceContextLoss\(\);/);
  assert.match(model, /drawing\.show\(width > 0 && height > 0\)/);
  assert.match(model, /cleanups\.push\(\(\) => drawing\.stop\(\)\)/);
});

test("a workspace pane nobody can see does not read its file", () => {
  const workspace = read("ProjectWorkspace.tsx");
  assert.match(workspace, /if \(!scope \|\| idle\) return;/);
  assert.match(workspace, /if \(running \|\| document\.hidden\) return;/);
  assert.match(workspace, /idle=\{hidden \|\| !visiblePaths\.has\(pane\.path\)\}/);
  assert.match(workspace, /\[conversation, eco, idle, onObserved/, "it reads again when it is back in view");
});

test("update checks and installed tool discovery run away from the window's thread", () => {
  const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  for (const name of ["update_available", "offline_update_status", "ui_update_available", "tool_catalog"]) {
    assert.match(lib, new RegExp(`async fn ${name}\\(\\) -> Result<[^{]+\\{\\s+ui_request::blocking\\(`), name);
  }
});
