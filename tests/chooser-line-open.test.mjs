import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const themed = '[data-effects="on"]:is([data-theme="netrunner"], [data-theme="retro84"])';

test("Netrunner and Retro84 chooser boxes open out of a line", () => {
  assert.ok(css.includes(`${themed} .folder-root > .folder-panel {\n  animation: chooser-line-up`));
  assert.ok(css.includes(`${themed} .folder-cascade > .folder-panel {\n  animation: chooser-line-side`));
  assert.match(css, /@keyframes chooser-line-up \{\s*0% \{ clip-path: inset\(100% 0 0 calc\(100% - 2px\)\)/);
  assert.match(css, /@keyframes chooser-line-side \{\s*0% \{ clip-path: inset\(calc\(100% - 2px\) 0 0 100%\)/);
});

test("the clip ends with the animation, so it never cuts off the box's glow", () => {
  for (const name of ["chooser-line-up", "chooser-line-side"]) {
    assert.match(css, new RegExp(`animation: ${name} var\\(--chooser-line-time\\) var\\(--chooser-line-ease\\) backwards;`));
  }
});

test("each theme has its own timing and reduced motion turns it off", () => {
  assert.match(css, /\[data-theme="netrunner"\] \{ --chooser-line-time: 260ms; --chooser-line-ease: steps\(8, end\); \}/);
  assert.match(css, /\[data-theme="retro84"\] \{ --chooser-line-time: 380ms;/);
  const reduced = css.slice(css.lastIndexOf("@media (prefers-reduced-motion: reduce)"));
  assert.ok(reduced.includes(":is(.folder-root, .folder-cascade) > .folder-panel") && reduced.includes("animation: none"));
});
