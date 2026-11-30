import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("council member boxes and PC pressure get the shared hover glow, but not while a control inside is hovered", () => {
  assert.match(css, /:is\(\.msg, \.note, \.thinking, \.request, \.agent, \.pc-pressure\):hover:not\(:has\(/);
});

test("council member boxes and PC pressure animate the glow like other boxes and respect reduced motion", () => {
  assert.match(css, /\.thinking, \.request, \.agent, \.pc-pressure, textarea, select,\s+input:not/);
  assert.match(css, /prefers-reduced-motion: reduce\) \{\s+:is\([^)]*\.agent, \.pc-pressure[^)]*\) \{\s+transition: none;/);
});