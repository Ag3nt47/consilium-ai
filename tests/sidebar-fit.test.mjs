import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { observeSidebarFit } from "../src/sidebar-fit.mjs";

function sidebar() {
  const frames = new Map();
  let nextFrame = 0;
  let resize, mutation;
  const view = {
    requestAnimationFrame(callback) { frames.set(++nextFrame, callback); return nextFrame; },
    cancelAnimationFrame(id) { frames.delete(id); },
    ResizeObserver: class {
      constructor(callback) { resize = this; this.callback = callback; }
      observe() {}
      disconnect() { this.disconnected = true; }
    },
    MutationObserver: class {
      constructor(callback) { mutation = this; this.callback = callback; }
      observe() {}
      disconnect() { this.disconnected = true; }
    },
  };
  const element = {
    ownerDocument: { defaultView: view },
    dataset: {}, offsetWidth: 260, offsetHeight: 600, clientHeight: 600,
    heights: [700, 650, 599, 560, 500],
    get scrollHeight() { return Math.max(this.clientHeight, this.heights[Number(this.dataset.fit)]); },
  };
  const tick = () => { const current = [...frames.values()]; frames.clear(); current.forEach((callback) => callback()); };
  const change = (target, addedNodes = [], removedNodes = [], type = "childList") => {
    mutation.callback([{ type, target, addedNodes, removedNodes }]);
    tick();
  };
  const stop = observeSidebarFit(element);
  return { element, frames, tick, change, stop, resized: () => { resize.callback(); tick(); }, observers: () => [resize, mutation] };
}

test("live status, text replacements and badge elements never relax a fitted sidebar", () => {
  const s = sidebar();
  assert.equal(s.element.dataset.fit, "2");
  // A live card gets shorter, but repeated text polls must not trigger the old 4s relax loop.
  s.element.heights = [580, 550, 520, 500, 480];
  const state = { classList: { contains: () => false } };
  for (let i = 0; i < 30; i++) {
    s.change(state, [{ nodeType: 3 }]);
    s.change(state, [{ nodeType: 1 }]);
    s.change(state, [], [], "characterData");
    s.resized(); // ResizeObserver delivery without an actual outer-size change isn't a refit.
    assert.equal(s.element.dataset.fit, "2");
  }
  // Genuine content growth can still make room for the fixed footer immediately.
  s.element.heights = [750, 710, 660, 599, 550];
  s.change(state, [], [], "characterData");
  assert.equal(s.element.dataset.fit, "3");
  s.stop();
});

test("actual resizing or removing a council card/conversation restores available space", () => {
  const s = sidebar();
  s.element.heights = [580, 550, 520, 500, 480];
  const list = { classList: { contains: (name) => name === "agent-list" } };
  s.change(list, [], [{ nodeType: 1 }]);
  assert.equal(s.element.dataset.fit, "0");

  s.element.heights = [700, 650, 599, 560, 500];
  s.element.offsetHeight = s.element.clientHeight = 500;
  s.resized();
  assert.equal(s.element.dataset.fit, "4");
  s.element.offsetHeight = s.element.clientHeight = 800;
  s.resized();
  assert.equal(s.element.dataset.fit, "0");

  s.element.offsetHeight = s.element.clientHeight = 600;
  s.resized();
  assert.equal(s.element.dataset.fit, "2");
  s.element.heights = [580, 550, 520, 500, 480];
  const conversations = { classList: { contains: (name) => name === "conversations" } };
  s.change(conversations, [], [{ nodeType: 1 }]);
  assert.equal(s.element.dataset.fit, "0");
  s.stop();
});

test("a scrolling sidebar stays bounded and unmount cancels pending work", () => {
  const s = sidebar();
  s.element.heights = [900, 850, 800, 750, 700];
  s.resized();
  assert.equal(s.element.dataset.fit, "4");
  s.observers()[0].callback();
  assert.equal(s.frames.size, 1);
  s.stop();
  assert.equal(s.frames.size, 0);
  assert.ok(s.observers().every((observer) => observer.disconnected));
});

test("council usage rows cannot inherit the provider tooltip", () => {
  const source = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const card = source.slice(source.indexOf("function AgentDot("), source.indexOf("function pressureColor("));
  const cardOpening = card.slice(card.indexOf("return ("), card.indexOf("<span"));
  assert.match(cardOpening, /data-hud-node=/);
  assert.doesNotMatch(cardOpening, /\btitle\s*=/);
  assert.match(card, /<span className="agent-kind" title=\{providerHint\}>/);
  assert.match(card, /<UsageMeter agent=\{agent\}/);
});
