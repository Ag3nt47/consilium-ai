import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import test from "node:test";
import { growSurface } from "../src/grown-surface.mjs";

const grow = (part, seed = 0, size = 48) => {
  const growing = growSurface(part, "#5b6b3a", seed, size);
  let steps = 0, step = growing.next();
  while (!step.done) { steps += 1; step = growing.next(); }
  return { ...step.value, steps };
};
const print = (pixels) => createHash("sha256").update(pixels).digest("hex");

test("a surface is painted one row at a time, so whoever asks can pause between rows", () => {
  const { steps, size, colour, relief } = grow({ pattern: "hide", shape: "loft", color2: "" });
  assert.equal(steps, size);
  assert.equal(colour.length, size * size * 4);
  assert.ok(relief.every((value, at) => at % 4 !== 3 || value === 255), "no hole in it");
});

test("the same look gives the same picture, and another look or place another one", () => {
  const hide = { pattern: "hide", shape: "loft", color2: "#1c2218" };
  assert.equal(print(grow(hide).colour), print(grow(hide).colour));
  const all = [grow(hide), grow(hide, 1), grow({ ...hide, shape: "box" }), grow({ ...hide, pattern: "scales" }), grow({ ...hide, pattern: "noise" })];
  assert.equal(new Set(all.map((one) => print(one.colour))).size, all.length);
});

test("models are given their surfaces before they are built, and none is painted while building", () => {
  const read = (name) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");
  for (const name of ["WidgetModel.tsx", "WidgetFilm.tsx"]) assert.match(read(name), /await prepareSurfaces\([^\n]*\(\) => !disposed\);\n\s*if \(disposed\) return;/, name);
  assert.doesNotMatch(read("model-build.ts"), /growSurface/);
  assert.match(read("model-surfaces.ts"), /await breathe\(\)/);
});
