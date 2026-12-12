import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("every theme gives the Building emblem its own look", () => {
  for (const theme of ["glass", "netrunner", "retro84"]) {
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] \\.build-badge \\{`), theme);
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] \\.build-badge-publishing`), `${theme} publishing`);
  }
});

test("themed emblem animations stop for reduced motion", () => {
  assert.match(css, /prefers-reduced-motion: reduce\)\s*\{\s*\[data-theme\] \.build-badge/);
});
