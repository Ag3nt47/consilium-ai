import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { autoRunBoxPlace } from "../src/autorun-box.mjs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const themed = '[data-effects="on"]:is([data-theme="netrunner"], [data-theme="retro84"])';

test("the Auto-run warning sits with its right edge above the button's, joined by the line", () => {
  const place = autoRunBoxPlace({ right: 620, top: 700 }, { width: 1240, height: 820 });
  assert.deepEqual(place, { right: 620, bottom: 129, maxHeight: 675, link: 0 });
});

test("the box stays inside a narrow window and says how far the line moved", () => {
  // The button ends 300px from the left: a 540px box cannot end there without leaving the window.
  const place = autoRunBoxPlace({ right: 300, top: 500 }, { width: 900, height: 600 });
  assert.equal(place.right, 900 - 16 - 540);
  assert.equal(place.link, 600 - place.right, "the line still starts above the button");
  const tiny = autoRunBoxPlace({ right: 200, top: 300 }, { width: 320, height: 400 });
  assert.equal(tiny.right, 16);
  assert.equal(tiny.link, 104);
  assert.ok(tiny.maxHeight >= 160);
});

test("no line is drawn when it could not meet the box, and the box never leaves the window", () => {
  // A button whose right edge is past the window's (scrolled or clipped).
  const past = autoRunBoxPlace({ right: 1300, top: 700 }, { width: 1240, height: 820 });
  assert.equal(past.right, 16);
  assert.equal(past.link, null);
  // A button at the very top leaves no room above: the box keeps a usable height.
  const top = autoRunBoxPlace({ right: 620, top: 4 }, { width: 1240, height: 820 });
  assert.equal(top.maxHeight, 160);
});

test("the warning opens out of a line like the chooser boxes, and reduced motion turns it off", () => {
  assert.ok(css.includes(`${themed} .autorun-dialog {\n  animation: chooser-line-up var(--chooser-line-time) var(--chooser-line-ease) backwards;`));
  assert.ok(css.includes(`${themed} .autorun-root.linked::before {`));
  assert.match(css, /\.autorun-root\.linked::before \{[^}]*animation: chooser-link-up calc\(var\(--chooser-line-time\) \* 0\.3\)/);
  const reduced = css.slice(css.lastIndexOf("@media (prefers-reduced-motion: reduce)"));
  assert.ok(reduced.includes(`${themed} .autorun-dialog,`) && reduced.includes(".autorun-root.linked::before {\n    animation: none;"));
});

test("the warning stays a modal dialog, anchored only when asked from the composer button", () => {
  assert.match(app, /className=\{`autorun-overlay\$\{autoRunPlace \? " from-button" : ""\}`\}\s*role="dialog"\s*aria-modal="true"/);
  assert.match(app, /setAutoRunAsk\(\{ anchor: \{ right: button\.right, top: button\.top \} \}\)/);
  assert.match(app, /Turn on Auto-run and auto-approve\?/);
});
