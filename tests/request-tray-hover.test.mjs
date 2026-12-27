import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  REQUEST_TRAY_ACTION_GUARD_MS,
  REQUEST_TRAY_HOVER_CLOSE_MS,
  REQUEST_TRAY_HOVER_OPEN_MS,
  createRequestTrayExpansion,
} from "../src/request-tray-expansion.mjs";

function setup(collapsed = true) {
  let at = 0;
  let timers = [];
  const states = [];
  const controller = createRequestTrayExpansion({
    collapsed,
    changed: (state) => states.push(state),
    later: (run, ms) => {
      const timer = { run, due: at + ms };
      timers.push(timer);
      return timer;
    },
    cancel: (timer) => { timers = timers.filter((candidate) => candidate !== timer); },
    now: () => at,
  });
  const wait = (ms) => {
    at += ms;
    for (const timer of timers.filter((candidate) => candidate.due <= at).sort((a, b) => a.due - b.due)) {
      timers = timers.filter((candidate) => candidate !== timer);
      timer.run();
    }
  };
  return { controller, states, wait };
}

test("the pending-request tray opens after a short hover and closes shortly after leaving", () => {
  const { controller, states, wait } = setup();
  controller.move(true);
  wait(REQUEST_TRAY_HOVER_OPEN_MS - 1);
  assert.equal(controller.snapshot().open, false);
  wait(1);
  assert.deepEqual(controller.snapshot(), { open: true, collapsed: true, hover: true, focus: false });
  assert.equal(controller.blocksAction(), true, "actions are guarded while expansion moves them");
  controller.move(false);
  wait(REQUEST_TRAY_HOVER_CLOSE_MS - 1);
  assert.equal(controller.snapshot().open, true);
  wait(1);
  assert.equal(controller.snapshot().open, false);
  assert.equal(states.length, 2);
});

test("clicking a hover-open tray pins it until the disclosure is clicked again", () => {
  const { controller, wait } = setup();
  controller.move(true);
  wait(REQUEST_TRAY_HOVER_OPEN_MS);
  controller.toggle();
  assert.deepEqual(controller.snapshot(), { open: true, collapsed: false, hover: false, focus: false });
  assert.equal(controller.blocksAction(), true, "pinning does not shorten the pointer safety window");
  controller.move(false);
  wait(REQUEST_TRAY_HOVER_CLOSE_MS * 2);
  assert.equal(controller.snapshot().open, true);
  controller.toggle();
  assert.equal(controller.snapshot().open, false);
  wait(REQUEST_TRAY_ACTION_GUARD_MS);
  assert.equal(controller.blocksAction(), false);
});

test("keyboard focus opens the tray and moving focus among its controls keeps it open", () => {
  const { controller } = setup();
  controller.focus(true);
  assert.deepEqual(controller.snapshot(), { open: true, collapsed: true, hover: false, focus: true });
  controller.focus(true);
  assert.equal(controller.snapshot().open, true, "focus moving within the tray changes nothing");
  controller.focus(false);
  assert.equal(controller.snapshot().open, false);
});

test("focus cannot strand a hover-open tray after the pointer has left", () => {
  const { controller, wait } = setup();
  controller.move(true);
  wait(REQUEST_TRAY_HOVER_OPEN_MS);
  controller.move(false);
  controller.focus(true);
  wait(REQUEST_TRAY_HOVER_CLOSE_MS);
  assert.equal(controller.snapshot().open, true, "focus retains the expansion");
  controller.focus(false);
  assert.equal(controller.snapshot().open, false);
});

test("a new pending item does not recreate or collapse an open tray", () => {
  const source = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const tray = source.slice(source.indexOf("function RequestTray("), source.indexOf("function agentState", source.indexOf("function RequestTray(")));
  assert.match(tray, /const expansionController = useRef<RequestTrayExpansionController \| null>\(null\);/);
  assert.match(tray, /const item = items\[index\];/);
  assert.doesNotMatch(tray, /controller\.reset\([^)]*(?:item|items|index)/,
    "changing the displayed or queued request must not reset expansion state");
});

test("the disclosure describes pinning a temporary opening and collapsing a pinned opening", () => {
  const source = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const tray = source.slice(source.indexOf("function RequestTray("), source.indexOf("function agentState", source.indexOf("function RequestTray(")));
  assert.match(tray, /title=\{expansion\.collapsed \? \(expansion\.open \? "Keep the request open" : "Show the request"\) : "Hide the request; the count stays"\}/);
  assert.match(tray, /\{expansion\.collapsed \? "▴" : "▾"\}/);
});

test("changing the displayed request reconciles focus after its focused action unmounts", () => {
  const source = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const tray = source.slice(source.indexOf("function RequestTray("), source.indexOf("function agentState", source.indexOf("function RequestTray(")));
  assert.match(tray, /controller\.focus\(Boolean\(tray\.current\?\.contains\(document\.activeElement\)\)\)/);
  assert.match(tray, /\[controller, item\?\.key\]/);
});

test("only real mouse movement controls hover and post-hover pointer actions are intercepted", () => {
  const source = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const tray = source.slice(source.indexOf("function RequestTray("), source.indexOf("function agentState", source.indexOf("function RequestTray(")));
  assert.match(tray, /event\.pointerType !== "mouse" \|\| \(event\.screenX === lastX && event\.screenY === lastY\)/);
  assert.match(tray, /event\.detail !== 0 && controller\.blocksAction\(\)/);
  assert.match(tray, /event\.target\.closest\("\.request-actions button"\)/);
  assert.match(tray, /onFocusCapture=\{\(\) => controller\.focus\(true\)\}/);
  assert.match(tray, /event\.currentTarget\.contains\(next\)\) controller\.focus\(false\)/);
  assert.match(tray, /document\.documentElement\.addEventListener\("mouseleave", leaveWindow\)/);
  assert.match(tray, /window\.addEventListener\("blur", leaveWindow\)/);
});
