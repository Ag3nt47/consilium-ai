import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const core = readFileSync(new URL("../src/card-reveal.css", import.meta.url), "utf8");
const skins = readFileSync(new URL("../src/card-reveal-themes.css", import.meta.url), "utf8");

test("the shared reveal changes paint without resizing the card or squishing text", () => {
  assert.match(core, /@keyframes card-anchor-extend\s*\{[\s\S]*?scaleX\(0\)/);
  assert.match(core, /@keyframes card-aperture-open\s*\{\s*from\s*\{ clip-path: inset\(0 0 100% 0\);/);
  assert.match(core, /@keyframes card-content-lock\s*\{[\s\S]*?opacity: 0/);
  assert.doesNotMatch(core, /scaleY|grid-template-rows/);
  assert.match(core, /var\(--rv-box-delay\) \+ 90ms \+ var\(--reveal-order, 0\) \* 24ms/);
  assert.match(core, /reveal-content:focus-within \{ animation: none; \}/);
});

test("the same pipeline uses distinct theme timing and respects motion settings", () => {
  assert.match(skins, /\[data-theme="netrunner"\][\s\S]*?--rv-anchor-duration: 85ms;[\s\S]*?--rv-box-duration: 150ms;/);
  assert.match(skins, /\[data-theme="retro84"\][\s\S]*?--rv-anchor-duration: 110ms;[\s\S]*?--rv-box-duration: 180ms;/);
  assert.match(skins, /\[data-theme="glass"\][\s\S]*?--rv-anchor-duration: 100ms;[\s\S]*?--rv-box-duration: 220ms;/);
  assert.match(core, /prefers-reduced-motion: reduce[\s\S]*?card-content-fade 120ms/);
  assert.match(core, /\[data-effects="off"\][\s\S]*?animation: none;/);
});

test("the moving trace keeps its horizontal offset inside the keyframes", () => {
  assert.match(skins, /@keyframes card-reveal-trace-tip\s*\{\s*from \{ left: 0;[^}]*\}\s*to \{ left: calc\(100% - 4px\);/);
});
