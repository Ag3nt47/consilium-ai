import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (rel) => readFileSync(new URL("../" + rel, import.meta.url), "utf8");
const app = read("src/App.tsx");
const jsx = app + read("src/branches.tsx");
const css = read("src/styles.css");
const decisions = ["request-actions", "command-actions", "confirm-actions", "autorun-buttons", "branch-actions", "send-buttons"];

test("only the topbar tools and the Ask chips collapse", () => {
  // Each strip's class list is a template: its fixed classes, then `has-on` while one of its
  // own buttons or chips is switched on.
  const found = [...jsx.matchAll(/className=\{`([^`$]*\bcollapsible-[a-z]+\b[^`$]*)\$\{[^`]*\? " has-on" : ""\}`\}/g)].map((m) => m[1]).sort();
  assert.deepEqual(found, ["composer-controls collapsible-ask composer-feature-bar", "topbar-tools collapsible-toolbar"]);
  assert.equal([...jsx.matchAll(/\bcollapsible-[a-z]+\b/g)].length, 2, "no other element collapses");
});

test("approve, deny, confirm, run and send buttons never collapse", () => {
  for (const name of decisions) {
    for (const m of jsx.matchAll(new RegExp("className=\"([^\"]*\\b" + name + "\\b[^\"]*)\"", "g"))) {
      assert.doesNotMatch(m[1], /collapsible/, name);
    }
    assert.doesNotMatch(css, new RegExp("collapsible[^{}]*\\." + name + "\\b"), name);
  }
});

test("collapsed controls expand on keyboard focus and never collapse without hover", () => {
  const hover = css.slice(css.indexOf("@media (hover: hover) {", css.indexOf("Hover-to-expand toolbars")));
  assert.match(hover, /\.collapsible-toolbar:not\(:hover\):not\(:focus-within\)/);
  assert.match(hover, /\.collapsible-ask\.has-on:not\(:hover\):not\(:focus-within\)/);
  const outside = css.replace(hover, "");
  assert.doesNotMatch(outside, /collapsible-[a-z]+:not\(:hover\)/, "collapse rules only inside @media (hover: hover)");
});

test("the handle stays under the pointer while the strip expands", () => {
  const start = css.indexOf("Hover-to-expand toolbars");
  const block = css.slice(start, css.indexOf("@media (hover: none)", start));
  assert.doesNotMatch(block, /toolbar-handle\s*\{[^}]*display:\s*none/, "handle must not hide on expand");
  assert.match(block, /\.collapsible-toolbar > \.toolbar-handle \{ order: 1; \}/, "handle must stay at the fixed right edge");
});

test("a strip knows it has a switched-on control from its own class, not from :has()", () => {
  // `:has(> .btn.on)` made the browser restyle the window on every change to the chat.
  assert.doesNotMatch(css, /collapsible-[a-z]+[^{}]*:has\(/);
  assert.match(app, /collapsible-toolbar\$\{auditOpen \|\| repoOpen \|\| branchesOpen \? " has-on" : ""\}/);
  assert.match(app, /collapsible-ask composer-feature-bar\$\{askChips\.some\(\(a\) => targets\.includes\(a\.id\)\) \? " has-on" : ""\}/);
  // The three buttons that can be switched on are the three the class is worked out from.
  const toolbar = app.slice(app.indexOf("topbar-tools collapsible-toolbar"), app.indexOf("</div>", app.indexOf("topbar-tools collapsible-toolbar")));
  const switched = [...toolbar.matchAll(/\$\{(\w+) \? "on" : ""\}/g)].map((m) => m[1]).sort();
  assert.deepEqual(switched, ["auditOpen", "branchesOpen", "repoOpen"]);
});
