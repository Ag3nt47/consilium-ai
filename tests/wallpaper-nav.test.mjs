import test from "node:test";
import assert from "node:assert/strict";
import { BING_MAX_INDEX, formatBingDate, stepWallpaperIndex, wallpaperDayLabel } from "../src/wallpaper-nav.mjs";

test("Previous goes one day older and stops at the oldest archived day", () => {
  assert.equal(stepWallpaperIndex(0, "prev"), 1);
  assert.equal(stepWallpaperIndex(6, "prev"), 7);
  assert.equal(stepWallpaperIndex(BING_MAX_INDEX, "prev"), BING_MAX_INDEX);
});

test("Next goes one day newer and stops at today", () => {
  assert.equal(stepWallpaperIndex(3, "next"), 2);
  assert.equal(stepWallpaperIndex(0, "next"), 0);
});

test("out-of-range or missing indexes are clamped before stepping", () => {
  assert.equal(stepWallpaperIndex(-4, "prev"), 1);
  assert.equal(stepWallpaperIndex(99, "next"), 6);
  assert.equal(stepWallpaperIndex(undefined, "prev"), 1);
});

test("day labels read naturally", () => {
  assert.equal(wallpaperDayLabel(0), "Today");
  assert.equal(wallpaperDayLabel(1), "Yesterday");
  assert.equal(wallpaperDayLabel(5), "5 days ago");
});

test("Bing dates are formatted, other values pass through", () => {
  assert.equal(formatBingDate("20261212"), "Dec 12, 2026");
  assert.equal(formatBingDate("20260101"), "Jan 1, 2026");
  assert.equal(formatBingDate("today"), "today");
  assert.equal(formatBingDate("20261332"), "20261332");
  assert.equal(formatBingDate(undefined), "");
});
