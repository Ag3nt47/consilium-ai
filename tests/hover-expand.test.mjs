import assert from "node:assert/strict";
import test from "node:test";
import { HOVER_CLOSE_MS, HOVER_OPEN_MS, createHoverExpand } from "../src/hover-expand.mjs";

/** A controller over plain objects, with a clock the test moves by hand. */
function setup() {
  let at = 0;
  let timers = [];
  const log = [];
  const hover = createHoverExpand({
    isOpen: (box) => box.open,
    setOpen: (box, open) => { box.open = open; log.push(`${open ? "open" : "close"} ${box.name}`); },
    later: (run, ms) => { const timer = { run, due: at + ms }; timers.push(timer); return timer; },
    cancel: (timer) => { timers = timers.filter((other) => other !== timer); },
  });
  const wait = (ms) => {
    at += ms;
    for (const timer of timers.filter((candidate) => candidate.due <= at).sort((a, b) => a.due - b.due)) {
      timers = timers.filter((other) => other !== timer);
      timer.run();
    }
  };
  const box = (name, open = false) => ({ name, open });
  return { hover, wait, box, log };
}

test("a box opens after the mouse has rested on it, and closes after the mouse has left", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a");
  hover.move(a);
  wait(HOVER_OPEN_MS - 1);
  assert.deepEqual(log, []);
  wait(1);
  assert.deepEqual(log, ["open a"]);
  hover.move(null);
  wait(HOVER_CLOSE_MS - 1);
  assert.equal(a.open, true);
  wait(1);
  assert.deepEqual(log, ["open a", "close a"]);
});

test("sweeping the mouse across several boxes opens none of them", () => {
  const { hover, wait, box, log } = setup();
  for (const name of ["a", "b", "c", "d"]) { hover.move(box(name)); wait(HOVER_OPEN_MS / 4); }
  hover.move(null);
  wait(5_000);
  assert.deepEqual(log, []);
});

test("coming back before it closes keeps the box open", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a");
  hover.move(a); wait(HOVER_OPEN_MS);
  hover.move(null); wait(HOVER_CLOSE_MS - 50);
  hover.move(a); wait(5_000);
  assert.deepEqual(log, ["open a"]);
});

test("a box that slides out from under a still pointer stays as it is", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a");
  hover.move(a); wait(HOVER_OPEN_MS);
  // The chat scrolled. No pointer movement was reported, so nothing was told to the controller.
  wait(60_000);
  assert.deepEqual(log, ["open a"]);
});

test("moving to another box closes the first and opens the second, one at a time", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a"); const b = box("b");
  hover.move(a); wait(HOVER_OPEN_MS);
  hover.move(b); wait(HOVER_OPEN_MS);
  assert.deepEqual(log, ["open a", "close a", "open b"]);
  assert.deepEqual([a.open, b.open], [false, true]);
});

test("a click on a box the hover opened keeps it open for good", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a");
  hover.move(a); wait(HOVER_OPEN_MS);
  assert.equal(hover.click(a), true, "the click must not toggle it shut");
  hover.move(null); wait(60_000);
  assert.deepEqual(log, ["open a"]);
  assert.equal(hover.click(a), false, "a later click is an ordinary toggle");
});

test("a box the reader opened or closed themself is never touched", () => {
  const { hover, wait, box, log } = setup();
  const mine = box("mine", true);
  hover.move(mine); wait(HOVER_OPEN_MS); hover.move(null); wait(60_000);
  assert.deepEqual(log, []);
  const a = box("a");
  hover.move(a);
  assert.equal(hover.click(a), false, "a click before the rest time is an ordinary toggle");
  a.open = true;
  wait(HOVER_OPEN_MS); hover.move(null); wait(60_000);
  assert.deepEqual(log, [], "the pending hover-open was dropped and the box is left open");
});

test("stopping closes the box the hover opened and drops what was pending", () => {
  const { hover, wait, box, log } = setup();
  const a = box("a"); const b = box("b");
  hover.move(a); wait(HOVER_OPEN_MS);
  hover.move(b);
  hover.stop();
  wait(60_000);
  assert.deepEqual(log, ["open a", "close a"]);
});

import { readFileSync } from "node:fs";

test("the chat feeds the controller real mouse movement only, and a click can keep a box open", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8").replace(/\r\n/g, "\n");
  const start = app.indexOf("const hover = createHoverExpand<HTMLDetailsElement>(");
  const wiring = app.slice(start, app.indexOf("}, [current, smoothChatMotion]);", start));
  assert.ok(start > 0);
  assert.match(wiring, /e\.pointerType !== "mouse" \|\| \(e\.screenX === lastX && e\.screenY === lastY\)\) return;/);
  assert.match(wiring, /closest<HTMLDetailsElement>\("details\.command-disclosure"\)/);
  assert.match(wiring, /hover\.click\(box\)\) e\.preventDefault\(\);/);
  assert.doesNotMatch(wiring, /mouseenter|mouseleave|mouseover|mouseout|pointerenter|pointerleave/, "boundary events also fire when the chat scrolls under a still pointer");
  assert.match(wiring, /hover\.stop\(\);/);
});
