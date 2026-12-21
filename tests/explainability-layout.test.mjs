import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  EXPLAINABILITY_BASELINE_HEIGHT,
  createSlotFloorState,
  nextSlotFloor,
  slotMinBlockSize,
} from "../src/explainability-layout.mjs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

function rule(selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`(?:^|\\r?\\n)${escaped}\\s*\\{([^}]*)\\}`));
  assert.ok(match, `missing ${selector} rule`);
  return match[1];
}

test("the live explainability panel spans the chat and keeps activity rows on one line", () => {
  const slot = rule(".thinking-slot");
  const thinking = rule(".thinking");
  const workers = rule(".thinking-slot.has-workers > .thinking");
  const text = rule(".thinking-text");
  const lines = rule(".activity-lines");
  const row = rule(".activity-line");
  const clippedText = rule(".activity-agent, .activity-task");

  assert.match(slot, /min-block-size:\s*56px/);
  assert.doesNotMatch(slot, /(^|[;\s])block-size:\s*56px/);
  assert.match(slot, /align-items:\s*flex-start/);
  assert.match(workers, /width:\s*100%/);
  assert.match(thinking, /width:\s*fit-content/);
  assert.match(thinking, /max-width:\s*100%/);
  assert.doesNotMatch(text, /overflow:\s*(?:auto|scroll)/);
  assert.doesNotMatch(lines, /max-(?:block-size|height):/);
  assert.doesNotMatch(lines, /overflow(?:-y|-x)?:\s*(?:auto|scroll)|scrollbar-width|overscroll-behavior/);
  assert.match(row, /white-space:\s*nowrap/);
  assert.match(clippedText, /text-overflow:\s*ellipsis/);
  assert.match(rule(".activity-task .typed"), /white-space:\s*inherit/);
});

test("explainability slot floor grows monotonically while active and resists shrink jitter", () => {
  let state = createSlotFloorState();
  state = nextSlotFloor(state, { active: true, contentHeight: 55, width: 900 });
  assert.equal(state.floor, 55);
  assert.equal(slotMinBlockSize(state.floor), "");

  state = nextSlotFloor(state, { active: true, contentHeight: 92.4, width: 900 });
  assert.equal(state.floor, 93);
  assert.equal(slotMinBlockSize(state.floor), "93px");

  // Shorter activity text or a typed-text restart must not shrink the slot mid-turn.
  state = nextSlotFloor(state, { active: true, contentHeight: 55, width: 900 });
  assert.equal(state.floor, 93);
  assert.equal(slotMinBlockSize(state.floor), "93px");

  // Brief idle gap before the settle timer clears still holds the floor.
  state = nextSlotFloor(state, { active: false, contentHeight: 0, width: 900 });
  assert.equal(state.floor, 93);
  assert.equal(slotMinBlockSize(state.floor), "93px");
});

test("explainability slot floor resets when horizontal width changes beyond tolerance", () => {
  let state = createSlotFloorState();
  state = nextSlotFloor(state, { active: true, contentHeight: 112, width: 700 });
  assert.equal(state.floor, 112);

  // Minor subpixel/scrollbar wobble within tolerance keeps the floor.
  state = nextSlotFloor(state, { active: true, contentHeight: 64, width: 702 });
  assert.equal(state.floor, 112);

  // Widening the chat pane lets fewer wrapped lines lower the height floor cleanly.
  state = nextSlotFloor(state, { active: true, contentHeight: 60, width: 1050 });
  assert.equal(state.floor, 60);
  assert.equal(slotMinBlockSize(EXPLAINABILITY_BASELINE_HEIGHT), "");
});
