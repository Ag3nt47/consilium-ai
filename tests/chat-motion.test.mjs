import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  SMOOTH_CHAT_FOLLOW_MS,
  chatMotionEnabled,
  chatScrollBehavior,
  scrollChatToEnd,
} from "../src/chat-motion.mjs";

test("chat motion respects effects, adaptive mode, and reduced motion", () => {
  assert.equal(chatMotionEnabled(true, "balanced", false), true);
  assert.equal(chatMotionEnabled(false, "balanced", false), false);
  assert.equal(chatMotionEnabled(true, "eco", false), false);
  assert.equal(chatMotionEnabled(true, "full", true), false);
  assert.equal(chatScrollBehavior(true), "smooth");
  assert.equal(chatScrollBehavior(false), "auto");
  assert.ok(SMOOTH_CHAT_FOLLOW_MS >= 300 && SMOOTH_CHAT_FOLLOW_MS <= 600);
});

test("scrolling to the end uses the current height and requested behavior", () => {
  const calls = [];
  const element = {
    scrollHeight: 840,
    scrollTo(options) { calls.push(options); },
  };
  scrollChatToEnd(element, "smooth");
  assert.deepEqual(calls, [{ top: 840, behavior: "smooth" }]);
});

test("message and card motion is one-shot and accessibility safe", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const reveal = readFileSync(new URL("../src/card-reveal.css", import.meta.url), "utf8");
  const styles = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(app, /if \(shown > 0 \|\| mine\)[\s\S]*?scrollIntoView/);
  assert.match(reveal, /card-content-lock[\s\S]*?translateY\(6px\)/);
  assert.match(styles, /\.request-tray-expansion\s*\{[\s\S]*?grid-template-rows: 0fr/);
  assert.match(styles, /\.chat-card-expansion\[data-open="true"\]/);
  assert.match(styles, /prefers-reduced-motion: reduce[\s\S]*?transition: none !important/);
});
