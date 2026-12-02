import assert from "node:assert/strict";
import test from "node:test";
import { pickVoice, voiceBaseName, voiceQuality } from "../src/voice-pick.mjs";

const v = (name, localService = true) => ({ name, localService });
const name = (x) => x?.name ?? null;

test("quality tiers and base names cover macOS and Windows voice names", () => {
  assert.equal(voiceQuality("Microsoft Aria Online (Natural) - English (United States)"), 2);
  assert.equal(voiceQuality("Ava (Premium)"), 2);
  assert.equal(voiceQuality("Daniel (Enhanced)"), 1);
  assert.equal(voiceQuality("Microsoft David - English (United States)"), 0);
  assert.equal(voiceBaseName("Microsoft Ryan Online (Natural) - English (United Kingdom)"), "Ryan");
  assert.equal(voiceBaseName("Ava (Premium)"), "Ava");
});

test("Windows natural voices beat the basic ones and stay distinct per AI", () => {
  const voices = [
    v("Microsoft David - English (United States)"),
    v("Microsoft Zira - English (United States)"),
    v("Microsoft Aria Online (Natural) - English (United States)", false),
    v("Microsoft Andrew Online (Natural) - English (United States)", false),
    v("Microsoft Ryan Online (Natural) - English (United Kingdom)", false),
  ];
  assert.match(name(pickVoice("claude", voices)), /Ryan Online/);
  assert.match(name(pickVoice("gpt", voices)), /Aria Online/);
  assert.match(name(pickVoice("gemini", voices)), /Andrew Online/);
});

test("a Premium voice beats the compact voice of the same name on macOS", () => {
  const voices = [v("Ava"), v("Ava (Premium)"), v("Daniel"), v("Evan (Enhanced)")];
  assert.equal(name(pickVoice("gpt", voices)), "Ava (Premium)");
  assert.equal(name(pickVoice("gemini", voices)), "Evan (Enhanced)");
  assert.equal(name(pickVoice("claude", voices)), "Daniel");
});

test("an unlisted good voice is used before a basic preferred one, without taking another AI's", () => {
  const voices = [v("Daniel"), v("Ava (Premium)"), v("Zoe (Premium)"), v("Lee (Premium)")];
  assert.equal(name(pickVoice("claude", voices)), "Lee (Premium)");
});

test("the person's choice wins, and an old base-name choice gets the best variant", () => {
  const voices = [v("Ava"), v("Ava (Premium)"), v("Samantha")];
  assert.equal(name(pickVoice("gpt", voices, "Samantha")), "Samantha");
  assert.equal(name(pickVoice("claude", voices, "Ava")), "Ava");
  assert.equal(name(pickVoice("claude", [v("Ava (Premium)"), v("Fred")], "Ava")), "Ava (Premium)");
  assert.equal(pickVoice("gpt", []), null);
});

test("localOnly falls back to the best local voice for the same AI", () => {
  const voices = [
    { name: "Microsoft Ryan Online (Natural) - English (United Kingdom)", localService: false },
    { name: "Microsoft George - English (United Kingdom)", localService: true },
    { name: "Daniel", localService: true },
  ];
  assert.equal(pickVoice("claude", voices).name, voices[0].name);
  assert.equal(pickVoice("claude", voices, "", true).name, "Daniel");
  // Local-only mode must never return an online voice.
  assert.equal(pickVoice("claude", voices.slice(0, 1), "", true), null);
});

test("local-only selection excludes an explicitly chosen online voice", () => {
  const online = {
    name: "Microsoft Ryan Online (Natural) - English (United Kingdom)",
    localService: false,
  };
  const local = { name: "Daniel", localService: true };
  assert.equal(pickVoice("claude", [online, local], online.name, true), local);
  assert.equal(pickVoice("claude", [online], online.name, true), null);
  assert.equal(pickVoice("claude", [], online.name, true), null);
});