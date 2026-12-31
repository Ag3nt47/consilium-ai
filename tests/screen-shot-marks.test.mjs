import assert from "node:assert/strict";
import test from "node:test";
import { isSlip, nudge, paint, partOf, result } from "../src/features/screen-shot/marks.mjs";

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
