import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  SMOOTH_CHAT_FOLLOW_MS,
  chatAtEnd,
  chatGlideStep,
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

test("entry waits until the following transcript reaches its bottom threshold", () => {
  assert.equal(chatAtEnd({ scrollHeight: 900, scrollTop: 600, clientHeight: 300 }), true);
  assert.equal(chatAtEnd({ scrollHeight: 900, scrollTop: 596, clientHeight: 300 }), true);
  assert.equal(chatAtEnd({ scrollHeight: 900, scrollTop: 595, clientHeight: 300 }), false);
});

test("following retains intermediate positions after a stalled frame and reaches the live bottom", () => {
  const end = 620;
  let top = chatGlideStep(207, end, 4_000);
  assert.equal(top, chatGlideStep(207, end, 48));
  assert.ok(top > 207 && top < end);
  for (let i = 0; i < 40 && top !== end; i++) {
    const next = chatGlideStep(top, end, 16);
    assert.ok(next > top && next <= end);
    top = next;
  }
  assert.equal(top, end);
  const extended = chatGlideStep(top, 950, 16);
  assert.ok(extended > top && extended < 950);
});

test("message and card motion is one-shot and accessibility safe", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  const material = readFileSync(new URL("../src/MaterialCard.tsx", import.meta.url), "utf8");
  const reveal = readFileSync(new URL("../src/card-reveal.css", import.meta.url), "utf8");
  const styles = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(app, /if \(shown > 0 \|\| mine\)[\s\S]*?followToEnd\(messagesRef\.current/);
  assert.match(app, /if \(smooth && followFrame\.current\) return;/);
  assert.match(app, /return stopFollow;/);
  assert.match(reveal, /card-content-lock[\s\S]*?translateY\(6px\)/);
  assert.match(styles, /\.request-tray-expansion\s*\{[\s\S]*?grid-template-rows: 0fr/);
  assert.match(styles, /\.chat-card-expansion\[data-open="true"\]/);
  assert.match(styles, /@media \(prefers-reduced-motion: reduce\) \{[\s\S]*?\.chat-card-expansion,\s*\.request-tray-expansion \{\s*transition: none !important/);
  assert.match(styles, /@supports selector\(details::details-content\) \{\s*@media \(prefers-reduced-motion: reduce\) \{\s*\.command-disclosure::details-content/);
  assert.match(styles, /\[data-effects="on"\]:not\(\[data-performance="eco"\]\) \.chat-card-expansion/);
  assert.match(styles, /\[data-effects="on"\]:not\(\[data-performance="eco"\]\) \.request-tray-expansion/);
  assert.match(material, /previewMounted[\s\S]*?MATERIAL_PREVIEW_COLLAPSE_MS/);
  assert.match(material, /aria-hidden=\{!preview\}[\s\S]*?inert=\{!preview \? true : undefined\}/);
});
