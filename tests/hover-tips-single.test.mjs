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
    this.children = [];
    this.hidden = false;
  }
  getAttribute(name) { return this.attrs.has(name) ? this.attrs.get(name) : null; }
  setAttribute(name, value) { this.attrs.set(name, String(value)); }
  removeAttribute(name) { this.attrs.delete(name); }
  hasAttribute(name) { return this.attrs.has(name); }
  closest(selector) {
    for (let el = this; el; el = el.parentElement) {
      if (selector.startsWith("button[data-chat-hint]")) {
        if (el.hasAttribute("data-chat-hint") && !el.hasAttribute("disabled")) return el;
      } else if (el.getAttribute("title") || el.hasAttribute("data-tip") || el.hasAttribute("data-tip-parked")) {
        return el;
      }
    }
    return null;
  }
  append(...children) { this.children.push(...children); }
  appendChild(child) { this.append(child); }
  replaceChildren(...children) { this.children = children; }
  getBoundingClientRect() { return { top: 0, bottom: 10, left: 0, width: 10, height: 10 }; }
  remove() {}
}

function setup({ effects = "on", reduced = false } = {}) {
  const listeners = {};
  const timeouts = new Map();
  const intervals = new Map();
  let timerId = 0;
  globalThis.Element = globalThis.HTMLElement = El;
  globalThis.document = {
    createElement: () => new El(),
    body: new El(),
    documentElement: { dataset: { effects } },
    addEventListener: (type, fn) => { listeners[type] = fn; },
    removeEventListener() {},
  };
  globalThis.window = {
    innerHeight: 800, innerWidth: 400,
    setTimeout: fn => { timeouts.set(++timerId, fn); return timerId; },
    clearTimeout: id => { timeouts.delete(id); },
    setInterval: fn => { intervals.set(++timerId, fn); return timerId; },
    clearInterval: id => { intervals.delete(id); },
    matchMedia: () => ({ matches: reduced }),
    addEventListener() {}, removeEventListener() {},
  };
  return {
    listeners, intervals, timeouts,
    bubble: () => document.body.children[0],
    nextTimeout() {
      const [id, fn] = timeouts.entries().next().value;
      timeouts.delete(id);
      fn();
    },
  };
}

/** Elements that would show a native tooltip (the browser uses the nearest `title`). */
const nativeTitles = (...els) => els.filter((el) => el.getAttribute("title"));

test("hovering a usage row opens exactly one tooltip, then restores every title", async () => {
  const { listeners } = setup();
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
  const { listeners } = setup();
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

test("pointer tips reveal one line and aperture while keeping the full description accessible", async () => {
  const fixture = setup();
  const { installHoverTips } = await import("../src/tooltip.ts");
  const uninstall = installHoverTips();
  const anchor = new El({ title: "Longer hint text", "aria-describedby": "existing" });
  fixture.listeners.mouseover({ target: anchor });
  fixture.nextTimeout();

  const bubble = fixture.bubble();
  assert.equal(document.body.children.length, 1);
  assert.equal(bubble.hidden, false);
  assert.equal(bubble.getAttribute("data-reveal-active"), "true");
  assert.equal(anchor.getAttribute("aria-describedby"), "existing consilium-hover-tip");
  const [decoration, content] = bubble.children;
  assert.deepEqual(decoration.children.map(child => child.className), ["reveal-aperture", "reveal-anchor"]);
  const [reserve, overlay] = content.children[0].children;
  assert.equal(reserve.textContent, "Longer hint text");
  assert.equal(overlay.getAttribute("aria-hidden"), "true");

  fixture.nextTimeout();
  const tick = fixture.intervals.values().next().value;
  tick();
  assert.equal(overlay.textContent, "L");
  fixture.listeners.mouseover({ target: new El({ "data-chat-hint": "Chat action" }), relatedTarget: anchor });
  assert.equal(bubble.hidden, true);
  assert.equal(fixture.intervals.size, 0);
  assert.equal(anchor.getAttribute("aria-describedby"), "existing");
  assert.equal(anchor.getAttribute("title"), "Longer hint text");
  uninstall();
});

test("keyboard focus, effects off and reduced motion show full text immediately", async () => {
  const { installHoverTips } = await import("../src/tooltip.ts");
  for (const options of [{}, { effects: "off" }, { reduced: true }]) {
    const fixture = setup(options);
    const uninstall = installHoverTips();
    const anchor = new El({ title: "Full hint text", "data-tip-focus": "" });
    if (Object.keys(options).length) {
      fixture.listeners.mouseover({ target: anchor });
      fixture.nextTimeout();
    } else {
      fixture.listeners.focusin({ target: anchor });
    }
    const bubble = fixture.bubble();
    assert.equal(bubble.hidden, false);
    assert.equal(bubble.hasAttribute("data-reveal-active"), false);
    assert.equal(bubble.children[1].textContent, "Full hint text");
    assert.equal(fixture.timeouts.size, 0);
    fixture.listeners.keydown({ key: "Escape" });
    assert.equal(anchor.hasAttribute("aria-describedby"), false);
    assert.equal(anchor.getAttribute("title"), "Full hint text");
    uninstall();
  }
});
