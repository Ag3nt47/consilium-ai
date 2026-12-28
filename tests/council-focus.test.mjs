import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  COUNCIL_FOCUS_IDLE_MS, COUNCIL_FOCUS_LEAVE_MS, councilFocus, councilRestTop, followCouncilFocus,
} from "../src/council-focus.mjs";

const member = (id, working = false, resting = false) => ({ id, working, resting });

test("the council rests on the top-most working AI, else the top-most AI that can answer", () => {
  // Every AI above Claude is out of usage and Claude is running: rest on Claude.
  assert.equal(councilFocus([member("gpt", false, true), member("gemini", false, true), member("claude", true), member("grok", true)]), "claude");
  // A working AI wins over an idle one above it, and over its own stale "out of usage" reading.
  assert.equal(councilFocus([member("gpt"), member("claude", true, true)]), "claude");
  // Nobody is working: the first AI that is not exhausted, switched off or missing.
  assert.equal(councilFocus([member("gpt", false, true), member("claude"), member("grok")]), "claude");
  assert.equal(councilFocus([member("gpt"), member("claude")]), "gpt");
  // Everyone is out: leave the list where it is.
  assert.equal(councilFocus([member("gpt", false, true), member("claude", false, true)]), null);
  assert.equal(councilFocus([]), null);
});

/** A 200px-high list of 80px cards with a 6px gap and 4px padding, like the sidebar's. */
function council(ids = ["gpt", "gemini", "claude", "grok", "llama"], hovered = false) {
  let clock = 0;
  let nextTimer = 0;
  const timers = new Map();
  const frames = [];
  const listeners = new Map();
  const boxListeners = new Map();
  const box = {
    matches: (selector) => selector === ":hover" && hovered,
    addEventListener(name, listener) { boxListeners.set(name, listener); },
    removeEventListener(name) { boxListeners.delete(name); },
  };
  let resize;
  const view = {
    performance: { now: () => clock },
    matchMedia: () => ({ matches: true }),
    setTimeout(callback, delay) { timers.set(++nextTimer, { callback, at: clock + delay }); return nextTimer; },
    clearTimeout(id) { timers.delete(id); },
    requestAnimationFrame(callback) { frames.push(callback); return frames.length; },
    cancelAnimationFrame() { frames.length = 0; },
    getComputedStyle: () => ({ paddingTop: "4px", overflowY: list.scrolls ? "auto" : "hidden" }),
    ResizeObserver: class {
      constructor(callback) { resize = this; this.callback = callback; this.observed = []; }
      observe(element) { this.observed.push(element); }
      disconnect() { this.observed = []; }
    },
  };
  const heights = Object.fromEntries(ids.map((id) => [id, 80]));
  const offset = (id) => 4 + ids.slice(0, ids.indexOf(id)).reduce((sum, other) => sum + heights[other] + 6, 0);
  const moves = [];
  const list = {
    ownerDocument: { defaultView: view },
    closest: (selector) => selector === ".agents" ? box : null,
    scrollTop: 0, clientHeight: 200, focused: false, scrolls: true,
    get scrollHeight() { return offset(ids.at(-1)) + heights[ids.at(-1)] + 4; },
    getBoundingClientRect: () => ({ top: 300 }),
    querySelectorAll: () => cards,
    querySelector: (selector) => (selector === ":focus-visible" && list.focused ? {} : null),
    addEventListener(name, listener) { listeners.set(name, listener); },
    removeEventListener(name) { listeners.delete(name); },
    scrollTo({ top, behavior }) { moves.push({ top, behavior }); list.scrollTop = top; },
  };
  const cards = ids.map((id) => ({
    dataset: { councilMember: id },
    getBoundingClientRect: () => ({ top: 300 + offset(id) - list.scrollTop }),
  }));
  const tick = () => { frames.splice(0).forEach((callback) => callback()); };
  const advance = (ms) => {
    clock += ms;
    for (const [id, timer] of [...timers]) if (timer.at <= clock) { timers.delete(id); timer.callback(); }
    tick();
  };
  const follow = followCouncilFocus(list);
  return {
    list, cards, heights, moves, tick, advance, follow, listeners, boxListeners, timers, frames,
    fire: (name, pointerType = "mouse") => (boxListeners.get(name) ?? listeners.get(name))({ pointerType }),
    resized: () => { resize.callback(); tick(); },
    observed: () => resize.observed,
  };
}

test("the resting position puts the card at the top of the list and stays inside the scroll range", () => {
  const c = council();
  assert.equal(councilRestTop(c.list, c.cards[0], 4), 0);
  assert.equal(councilRestTop(c.list, c.cards[2], 4), 172);
  // The last cards cannot reach the top: the list stops at its end.
  assert.equal(councilRestTop(c.list, c.cards[4], 4), c.list.scrollHeight - c.list.clientHeight);
  c.list.scrollTop = 172;
  assert.equal(councilRestTop(c.list, c.cards[2], 4), 172, "the answer does not depend on where the list is now");
});

test("the list glides to the working AI and moves on when another one takes over", () => {
  const c = council();
  c.follow.rest("claude", true);
  assert.deepEqual(c.moves, [], "it waits for layout before measuring");
  c.tick();
  assert.deepEqual(c.moves, [{ top: 172, behavior: "smooth" }]);
  c.follow.rest("claude", true);
  c.tick();
  assert.equal(c.moves.length, 1, "a list already resting on its card does not scroll again");
  c.follow.rest("gpt", false);
  c.tick();
  assert.deepEqual(c.moves.at(-1), { top: 0, behavior: "auto" }, "reduced motion jumps");
  c.follow.rest(null, true);
  c.tick();
  assert.equal(c.moves.length, 2, "with nobody to rest on the list stays put");
});

test("a card above that grows keeps the resting card at the top", () => {
  const c = council();
  c.follow.rest("claude", true);
  c.tick();
  assert.deepEqual(c.observed().length, 6, "the list and every card are watched for size changes");
  c.heights.gpt = 130;
  c.resized();
  assert.deepEqual(c.moves.at(-1), { top: 222, behavior: "smooth" });
});

test("hovering anywhere in the Council box pauses all jumps until exit, then follows only the latest AI", () => {
  const c = council();
  c.follow.rest("claude", true);
  assert.equal(c.frames.length, 1);
  c.fire("pointerenter");
  assert.equal(c.frames.length, 0, "cancel the queued first measurement");
  c.fire("wheel");
  c.list.scrollTop = 145;
  c.follow.rest("gpt", true);
  c.heights.gpt = 100;
  c.resized();
  c.advance(10 * COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.list.scrollTop, 145, "a motionless mouse still owns the list");
  assert.equal(c.timers.size, 0);
  assert.equal(c.moves.length, 0);
  c.fire("pointerleave");
  c.follow.rest("gemini", false);
  c.resized();
  c.advance(COUNCIL_FOCUS_LEAVE_MS - 1);
  assert.equal(c.moves.length, 0);
  c.advance(1);
  assert.deepEqual(c.moves, [{ top: 106, behavior: "auto" }]);
  c.advance(COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.moves.length, 1);
});

test("a mouse already over the box on mount and re-entry during the leave delay both hold the list", () => {
  const c = council(undefined, true);
  c.list.scrollTop = 121;
  c.follow.rest("gpt", true);
  c.advance(2 * COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.moves.length, 0);
  c.fire("pointerleave");
  c.advance(COUNCIL_FOCUS_LEAVE_MS - 1);
  c.fire("pointerenter");
  c.advance(2 * COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.moves.length, 0);
  c.fire("pointerleave");
  c.advance(COUNCIL_FOCUS_LEAVE_MS);
  assert.deepEqual(c.moves, [{ top: 0, behavior: "smooth" }]);
});

test("entering during an active glide freezes the current scroll position", () => {
  const c = council();
  c.follow.rest("claude", true);
  c.tick();
  c.list.scrollTop = 40; // the browser is partway through the requested smooth scroll
  c.fire("pointerenter");
  assert.deepEqual(c.moves.at(-1), { top: 40, behavior: "instant" });
  c.list.scrollTop = 95;
  c.fire("pointerleave", "touch");
  c.advance(2 * COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.list.scrollTop, 95);
  c.fire("pointerleave");
  c.advance(COUNCIL_FOCUS_LEAVE_MS);
  assert.deepEqual(c.moves.at(-1), { top: 172, behavior: "smooth" });
});

test("touch and wheel input without a hovering mouse retain the idle delay", () => {
  const c = council();
  c.follow.rest("gpt", true);
  c.tick();
  c.fire("pointerenter", "touch");
  c.fire("touchmove", "touch");
  c.fire("wheel");
  c.list.scrollTop = 150; // the person scrolled down to read another card
  c.follow.rest("claude", true);
  c.tick();
  assert.equal(c.moves.length, 0, "never scroll under the pointer");
  c.advance(COUNCIL_FOCUS_IDLE_MS - 1);
  assert.equal(c.moves.length, 0);
  c.advance(1);
  assert.deepEqual(c.moves.at(-1), { top: 172, behavior: "smooth" });

  c.fire("pointermove");
  c.list.scrollTop = 0;
  c.fire("pointerleave");
  c.advance(COUNCIL_FOCUS_LEAVE_MS - 1);
  assert.equal(c.moves.length, 1);
  c.advance(1);
  assert.equal(c.moves.length, 2, "it returns to its card soon after the pointer leaves");
  assert.equal(c.list.scrollTop, 172);
});

test("a council that does not scroll is never moved off its first card", () => {
  const c = council();
  c.list.scrolls = false;
  c.follow.rest("claude", true);
  c.tick();
  assert.equal(c.moves.length, 0);
  c.list.scrollTop = 40; // left over from when the council was longer
  c.follow.rest("grok", true);
  c.tick();
  assert.deepEqual(c.moves, [{ top: 0, behavior: "smooth" }]);
});

test("keyboard focus inside the list keeps its place until focus moves on", () => {
  const c = council();
  c.list.focused = true;
  c.follow.rest("claude", true);
  c.tick();
  assert.equal(c.moves.length, 0);
  c.list.focused = false;
  c.advance(COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.moves.length, 1);
});

test("stopping removes every listener, observer and pending move", () => {
  const c = council();
  c.fire("wheel");
  c.follow.rest("claude", true);
  c.tick();
  assert.equal(c.timers.size, 1);
  c.follow.stop();
  assert.equal(c.listeners.size, 0);
  assert.equal(c.boxListeners.size, 0);
  assert.equal(c.timers.size, 0);
  assert.equal(c.observed().length, 0);
  c.advance(COUNCIL_FOCUS_IDLE_MS);
  assert.equal(c.moves.length, 0);
});

test("the sidebar marks each council card and feeds the list its resting AI", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  assert.match(app, /const scrollCouncil = councilList\.ordered\.length \+ archivedLocalCount \+ pendingPins\.length >= 5;/);
  assert.match(app, /<div className=\{`agent-list\$\{scrollCouncil \? " scrolls" : ""\}`\} ref=\{councilListRef\}>/);
  assert.match(app, /<div data-council-member=\{a\.id\}/);
  assert.match(app, /const readyInChat = \(a: AgentInfo\) => a\.available && !isExhausted\(a\) && !isLocalOffline\(a\) && !offHere\.includes\(a\.id\)/);
  assert.match(app, /resting: !readyInChat\(a\)/);
  assert.match(app, /useCouncilFocus\(councilListRef, councilFocusId, prefs\.effects && !reducedMotion,/);
});
