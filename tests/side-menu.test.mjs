import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const [menu, app, css, styles] = ["src/SideMenu.tsx", "src/App.tsx", "src/side-menu.css", "src/styles.css"].map(read);

test("the left menu is there at every start: how it was left is never saved", () => {
  assert.match(menu, /useState<MenuMode>\("shown"\)/);
  assert.doesNotMatch(menu, /localStorage|prefs/);
});

test("whatever hides the menu leaves a named button that brings it back", () => {
  assert.match(menu, /if \(menu\.mode === "shown"\) return null;/);
  assert.match(menu, /☰ Menu/);
  // Outside the menu, or it would be hidden with it.
  const bar = app.indexOf('<header className="topbar">');
  assert.ok(app.indexOf("<MenuReturn menu={sideMenu} />") > bar && bar > app.indexOf("</aside>"));
  // Only auto-hide reacts to the mouse at the edge.
  assert.match(menu, /menu\.mode === "hover" && !menu\.out && <div className="menu-edge"/);
});

test("a menu that is slid away cannot be reached with Tab, and dialogs opened from it lie above it", () => {
  assert.match(css, /:not\(\[data-menu-out\]\) > \.sidebar \{[^}]*visibility: hidden/);
  const layer = Number(/\.app\.app\[data-menu="hover"\] > \.sidebar \{[^}]*z-index: (\d+)/.exec(css)[1]);
  const dialogs = Number(/^\.modal-backdrop \{[^}]*z-index: (\d+)/m.exec(styles)[1]);
  assert.ok(layer < dialogs, `${layer} is under ${dialogs}`);
});

test("the top bar keeps its height when the page under it is full", () => {
  assert.match(styles, /^\.topbar \{[^}]*flex-shrink: 0;/m);
});
