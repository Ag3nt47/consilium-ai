import assert from "node:assert/strict";
import test from "node:test";
import { fallbackBriefing, isNoise, limitBriefing, sanitizeForSpeech, speechPriority } from "../src/speech-briefing.mjs";

test("spoken output omits command blocks, JSON, URLs, paths, and stack traces without changing chat", () => {
  const chat = [
    "# API status", "**CUDA** works.", "Read [the note](https://example.com) under \"C:\\Long Project\\src\\voice.ts\".",
    "\x60\x60\x60powershell", "Get-Content VeryLongSecret", "\x60\x60\x60",
    '{"raw":{"deep": [1, 2, {"path":"internal"}]}}', "Traceback (most recent call last):",
    '  File "d.py", line 4', "  at Module.Func()", "PySide6 is ready.",
  ].join("\n");
  const spoken = sanitizeForSpeech(chat);
  assert.match(spoken, /A P I status/);
  assert.match(spoken, /coo duh works/);
  assert.match(spoken, /the note/);
  assert.match(spoken, /a file path/);
  assert.match(spoken, /I included the code in chat/);
  assert.match(spoken, /I included structured details in chat/);
  assert.match(spoken, /Pie side six/);
  assert.doesNotMatch(spoken, /https|Get-Content|VeryLongSecret|Module\.Func|internal|Traceback|Long Project/);
  assert.match(chat, /Get-Content VeryLongSecret/);
});

test("phrasing customization matches complete terms and does not apply expansions recursively", () => {
  assert.equal(sanitizeForSpeech("API and APIs with Qwen.", { API: "Qwen endpoint", Qwen: "Quen" }),
    "Qwen endpoint and APIs with Quen.");
});

test("normal briefings fit two sentences and 25 words, including version numbers", () => {
  const version = limitBriefing("Version 0.3.83 is ready. The checks passed. A third sentence.");
  assert.equal(version, "Version 0.3.83 is ready. The checks passed.");
  const long = limitBriefing("Here is the update " + "details ".repeat(45) + ". Please review.");
  assert.ok(long.split(/\s+/).length <= 25);
  assert.match(long, /Details are in chat\.$/);
});

test("duplicate agreements skip the spoken floor and short replies combine", () => {
  assert.equal(isNoise("I agree."), true);
  assert.equal(fallbackBriefing(["I agree.", "Thanks.", "No update."]), "");
  const briefing = fallbackBriefing(["The tests passed.", "The tests passed.", "A review is ready."]);
  assert.match(briefing, /The tests passed/);
  assert.match(briefing, /A review is ready/);
  assert.equal((briefing.match(/The tests passed/g) ?? []).length, 1);
});

test("explicit requests and errors outrank routine council replies", () => {
  assert.equal(speechPriority({ kind: "message", text: "The tests pass." }), 1);
  assert.equal(speechPriority({ kind: "message", text: "The tests failed." }), 5);
  assert.equal(speechPriority({ kind: "message", text: "Need your approval.", requests: ["approval"] }), 10);
  assert.equal(speechPriority({ kind: "error", text: "Lost connection." }), 10);
});
