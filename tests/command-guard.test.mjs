import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { caughtAt, programNote, programState } from "../src/features/command-guard/words.mjs";

const program = (how, asked = null, installed = true) => ({ name: "x", installed, how, asked });

test("a program is only said to ask first once it has done so", () => {
  assert.equal(programState(program("before"), true).text, "Not seen yet");
  assert.deepEqual(programState(program("before", 1), true), { tone: "good", text: "Asks before each" });
  assert.equal(programState(program("before", 1), false).text, "Off");
  assert.equal(programState(program("starting"), true).text, "Read as it starts");
});

test("a program whose commands cannot be read is never shown as safe", () => {
  for (const on of [true, false]) assert.equal(programState(program("none"), on).tone, "warn");
  assert.match(programNote(program("none")), /none can be read/);
  assert.equal(programState(program("none", null, false), true).text, "Not installed");
});

test("every place the engine names has words", async () => {
  const engine = await readFile(new URL("../src-tauri/src/command_guard/mod.rs", import.meta.url), "utf8");
  const places = new Set([...engine.matchAll(/at: "(\w+)"\.into\(\)/g)].map((found) => found[1]));
  assert.deepEqual([...places].sort(), ["box", "hook", "stream"]);
  for (const place of places) assert.notEqual(caughtAt(place), place);
});
