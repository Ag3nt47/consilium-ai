import { test } from "node:test";
import assert from "node:assert/strict";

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
      if (el.getAttribute("title") || el.hasAttribute("data-tip") || el.hasAttribute("data-tip-parked")) return el;
    }
    return null;
  }
  getBoundingClientRect() { return { top: 0, bottom: 10, left: 0, width: 10, height: 10 }; }
  remove() {}
}

function setup() {
  const listeners = {};
  globalThis.Element = globalThis.HTMLElement = El;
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
const nativeTitles = (...els) => els.filter((el) => el.getAttribute("title"));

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

test("moving from a forecast source to its row shows the correct replacement tooltip", async () => {
  const listeners = setup();
  const { installHoverTips } = await import("../src/tooltip.ts");
  const uninstall = installHoverTips();
  const forecast = new El({ title: "Reset forecast" });
  const link = new El({ title: "Forecast source", "data-tip": "Open forecast source" }, forecast);
  listeners.mouseover({ target: link });
  assert.deepEqual(nativeTitles(forecast, link), []);
  assert.equal(link.getAttribute("data-tip"), "Open forecast source");

  listeners.mouseover({ target: forecast, relatedTarget: link });
  assert.equal(link.getAttribute("title"), "Forecast source");
  assert.equal(forecast.getAttribute("data-tip"), "Reset forecast");
  forecast.setAttribute("title", "Updated reset forecast");
  listeners.mousedown();
  assert.equal(forecast.getAttribute("title"), "Updated reset forecast");
  assert.equal(link.getAttribute("data-tip"), "Open forecast source");
  uninstall();
});
