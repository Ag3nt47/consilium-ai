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
  assert.match(skins, /\[data-theme="netrunner"\][\s\S]*?--rv-anchor-duration: 85ms;[\s\S]*?--rv-box-duration: 190ms;/);
  assert.match(skins, /\[data-theme="retro84"\][\s\S]*?--rv-anchor-duration: 110ms;[\s\S]*?--rv-box-duration: 220ms;/);
  assert.match(skins, /\[data-theme="glass"\][\s\S]*?--rv-anchor-duration: 100ms;[\s\S]*?--rv-box-duration: 260ms;/);
  assert.match(core, /prefers-reduced-motion: reduce[\s\S]*?card-content-fade 120ms/);
  assert.match(core, /\[data-effects="off"\][\s\S]*?animation: none;/);
});

test("the moving trace keeps its horizontal offset inside the keyframes", () => {
  assert.match(skins, /@keyframes card-reveal-trace-tip\s*\{\s*from \{ left: 0;[^}]*\}\s*to \{ left: calc\(100% - 4px\);/);
});

test("Netrunner message and nested card phases are sequential with a two-pixel sweep", () => {
  assert.match(skins, /:is\(\[data-reveal="message"\], \[data-reveal="command"\], \[data-reveal="module"\]\) \{\s*--rv-anchor-duration: 420ms;\s*--rv-box-delay: var\(--rv-anchor-duration\);\s*--rv-box-duration: 380ms;\s*--rv-content-delay: calc\(var\(--rv-anchor-duration\) \+ var\(--rv-box-duration\)\);\s*--rv-anchor-height: 2px;/);
  assert.match(skins, /animation: netrunner-box-open var\(--rv-box-duration\) cubic-bezier\(\.25, \.1, \.25, 1\)\s+calc\(var\(--rv-reveal-offset\) \+ var\(--rv-box-delay\)\) backwards/);
  assert.match(skins, /@keyframes netrunner-box-open\s*\{\s*from \{ clip-path: inset\(0 0 100% 0\); \}\s*to \{ clip-path: inset\(0\); \}/);
  assert.match(skins, /data-reveal-speaker="system"[^\n]*\.reveal-anchor\s*\{[\s\S]*?inline-size: 50%;[\s\S]*?transform-origin: left center;/);
  assert.match(skins, /data-reveal-speaker="system"[^\n]*\.reveal-anchor-opposite\s*\{\s*display: block;[\s\S]*?transform-origin: right center;/);
  assert.match(skins, /@keyframes netrunner-system-box-open\s*\{\s*from \{ clip-path: inset\(50% 0 50% 0\); \}/);
  assert.match(skins, /animation: netrunner-content-ready var\(--rv-content-delay\) steps\(1, end\) var\(--rv-reveal-offset\) both/);
  assert.match(skins, /@keyframes netrunner-content-ready\s*\{\s*from \{ opacity: 0; visibility: hidden; \}/);
  const typing = readFileSync(new URL("../src/typed.tsx", import.meta.url), "utf8");
  assert.doesNotMatch(typing, /key=\{text\}/);
  assert.match(typing, /card-writing-cursor">█/);
});
