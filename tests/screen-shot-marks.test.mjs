import assert from "node:assert/strict";
import test from "node:test";
import { emptyCapture, isSlip, nudge, paint, partOf, result, updateCapture } from "../src/features/screen-shot/marks.mjs";

test("a part is drawn from any corner and stays in the picture", () => {
  assert.deepEqual(partOf({ x: 90, y: 40 }, { x: -20, y: 10.4 }, 100, 50), { x: 0, y: 10, width: 90, height: 30 });
  assert.ok(isSlip(partOf({ x: 5, y: 5 }, { x: 7, y: 40 }, 100, 50)));
});

test("the arrow keys move and size a part and cannot push it out", () => {
  const part = { x: 98, y: 0, width: 100, height: 50 };
  assert.deepEqual(nudge(part, "ArrowRight", false, 200, 100), { ...part, x: 100 });
  assert.deepEqual(nudge(nudge(part, "ArrowRight", false, 200, 100), "ArrowRight", false, 200, 100), { ...part, x: 100 });
  assert.deepEqual(nudge(part, "ArrowRight", true, 200, 100), { ...part, width: 102 });
  assert.equal(nudge({ ...part, height: 3 }, "ArrowUp", true, 200, 100).height, 2);
});

test("the last cut counts, and what is covered is painted over the finished picture", () => {
  const cut = { x: 10, y: 20, width: 50, height: 40 }, hidden = { x: 15, y: 25, width: 5, height: 5 };
  const edits = [{ kind: "cut", part: { x: 0, y: 0, width: 9, height: 9 } }, { kind: "cover", part: hidden }, { kind: "cut", part: cut }, { kind: "mark", part: hidden }];
  assert.deepEqual(result(edits, 100, 100), { cut, painted: [edits[1], edits[3]] });
  assert.deepEqual(result([], 100, 80).cut, { x: 0, y: 0, width: 100, height: 80 });
  const did = [];
  paint({ drawImage: (...a) => did.push(["draw", ...a.slice(1)]), fillRect: (...a) => did.push(["cover", ...a]), strokeRect: (...a) => did.push(["mark", ...a]) }, {}, edits, 100, 100);
  assert.deepEqual(did, [["draw", 10, 20, 50, 40, 0, 0, 50, 40], ["cover", 5, 5, 5, 5], ["mark", 5, 5, 5, 5]]);
});

const capture = { type: "capture", images: ["first", "second"], note: "" };
const cover = { kind: "cover", part: { x: 15, y: 25, width: 6, height: 8 } };
const cut = { kind: "cut", part: { x: 10, y: 20, width: 50, height: 40 } };

test("reselecting the current screen keeps its cover", () => {
  const state = [capture, { type: "add", edit: cover }, { type: "select", at: 0 }].reduce(updateCapture, emptyCapture);
  assert.deepEqual(state.screens[state.chosen].edits, [cover]);
});

test("undo on another screen preserves the crop and black cover in the first screen's export", () => {
  const first = [capture, { type: "add", edit: cut }, { type: "add", edit: cover }].reduce(updateCapture, emptyCapture);
  const mark = { kind: "mark", part: cover.part };
  const second = [
    { type: "select", at: 1 }, { type: "add", edit: mark }, { type: "add", edit: cut }, { type: "undo" },
  ].reduce(updateCapture, first);
  assert.deepEqual(second.screens[second.chosen].edits, [mark]);
  const back = updateCapture(second, { type: "select", at: 0 });
  const { image, edits } = back.screens[back.chosen];
  const drawn = [];
  const context = {
    drawImage: (...args) => drawn.push(args),
    fillRect: (...args) => drawn.push([context.fillStyle, ...args]),
  };
  paint(context, image, edits, 100, 100);
  assert.deepEqual(drawn, [["first", 10, 20, 50, 40, 0, 0, 50, 40], ["#000", 5, 5, 6, 8]]);
  assert.deepEqual(back.screens[1].edits, [mark]);
});

test("retaking even identical pictures starts a new editor on the first screen with no edits", () => {
  const before = [
    capture, { type: "add", edit: cut }, { type: "select", at: 1 }, { type: "add", edit: cover },
  ].reduce(updateCapture, emptyCapture);
  const after = updateCapture(before, capture);
  assert.notEqual(after.id, before.id);
  assert.equal(after.chosen, 0);
  assert.deepEqual(after.screens.map((screen) => screen.edits), [[], []]);
});
