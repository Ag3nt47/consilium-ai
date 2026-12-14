import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// A minimal DOM: enough for installHoverTips to run against a card > usage-row tree.
class El {
  constructor(attrs = {}, parent = null) {
    this.attrs = new Map(Object.entries(attrs));
    this.parentElement = parent;
    this.isConnected = true;
    this.style = {};
    this.textContent = "";
    this.classList = { add() {}, remove() {} };
  }
  getAttribute(name) { return this.attrs.has(name) ? this.attrs.get(name) : null; }
  setAttribute(name, value) { this.attrs.set(name, String(value)); }
  removeAttribute(name) { this.attrs.delete(name); }
  hasAttribute(name) { return this.attrs.has(name); }
  closest() {
    for (let el = this; el; el = el.parentElement) {
      if (el.hasAttribute("title") || el.hasAttribute("data-tip")) return el;
    }
    return null;
  }
  getBoundingClientRect() { return { top: 0, bottom: 10, left: 0, width: 10, height: 10 }; }
  remove() {}
}

function setup() {
  const listeners = {};
  globalThis.document = {
    createElement: () => new El(),
    body: { appendChild() {} },
    addEventListener: (type, fn) => { listeners[type] = fn; },
    removeEventListener() {},
  };
  globalThis.window = {
    innerHeight: 800, innerWidth: 400,
    setTimeout: () => 0, clearTimeout() {},
    addEventListener() {}, removeEventListener() {},
  };
  return listeners;
}

/** Elements that would show a native tooltip (the browser uses the nearest `title`). */
const nativeTitles = (...els) => els.filter((el) => el.hasAttribute("title"));

test("hovering a usage row opens exactly one tooltip, then restores every title", async () => {
  const listeners = setup();
  const { installHoverTips } = await import("../src/tooltip.ts");
  const uninstall = installHoverTips();
  const card = new El({ title: "Card note" });
  const row = new El({ title: "Weekly: 47% left" }, card);
  const label = new El({}, row);

  listeners.mouseover({ target: label });
  assert.deepEqual(nativeTitles(card, row), [], "no native tooltip may sit beside the bubble");
  assert.equal(row.getAttribute("data-tip"), "Weekly: 47% left");

  listeners.mousedown();
  assert.equal(card.getAttribute("title"), "Card note");
  assert.equal(row.getAttribute("title"), "Weekly: 47% left");
  assert.equal(card.hasAttribute("data-tip-parked"), false);
  uninstall();
});

test("the council card keeps its general note on the status label, not the whole card", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const card = app.slice(app.indexOf("className={`agent agent-${agent.id}"));
  const opening = card.slice(0, card.indexOf(">\n"));
  assert.doesNotMatch(opening, /\btitle=/);
  assert.match(app, /<span className="agent-state" title=\{statusTip\}>\{label\}<\/span>/);
  assert.match(app, /<div className="usage-row" title=\{note \?/);
});

test("narrow sidebars wrap names and reset times instead of cutting them off", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  const rule = (sel) => css.match(new RegExp(`\\n${sel.replace(/[.>:*]/g, "\\$&")} \\{([^}]*)\\}`))?.[1] ?? "";
  for (const sel of [".agent-name", ".usage-name", ".usage-label > :last-child"]) {
    assert.doesNotMatch(rule(sel), /text-overflow: ellipsis/, sel);
  }
  assert.match(rule(".usage-value"), /flex-wrap: wrap/);
});
