import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";

// Execute the actual App callbacks, including their entry guards.
const app = await readFile(new URL("../src/App.tsx", import.meta.url), "utf8");
const constructors = [...app.matchAll(/\bconst l = new Listener\(/g)];
assert.equal(constructors.length, 1, "Expected one App Listener construction");
const start = constructors[0].index;
const tail = app.slice(start);
const followingStart = /\r?\n[ \t]*l\.start\(\);/.exec(tail);
assert.ok(followingStart, "Cannot locate the end of Listener construction");
const callbackSource = tail.slice(0, followingStart.index);

function fixture() {
  const effects = [];
  const record = (name) => (...args) => { effects.push([name, ...args]); };
  const currentRef = { current: "chat-a" };
  const voiceRef = { current: true };
  const sp = {
    speakingText: "",
    isPaused: false,
    pause() {
      sp.isPaused = true;
      effects.push(["pause"]);
    },
    stop: record("stop"),
    sayThinking: record("thinking"),
  };
  let callbacks;

  vm.runInNewContext(callbackSource, {
    current: "chat-a",
    currentRef,
    voiceRef,
    sp,
    Listener: class {
      constructor(onInterim, onUtterance, onError) {
        callbacks = { onInterim, onUtterance, onError };
      }
    },
    setHeard: record("heard"),
    setInterrupting: record("interrupting"),
    clearResume: record("clear-resume"),
    armResume: record("arm-resume"),
    startsInterrupt: () => true,
    isEcho: () => false,
    members: [{ id: "claude", name: "Claude" }],
    voiceCommandRef: {
      current(text) {
        effects.push(["command", text]);
        return false;
      },
    },
    sendTextRef: {
      current(text) {
        effects.push(["send", currentRef.current, text]);
      },
    },
    dictation: { fail: record("dictation-error") },
    setError: record("error"),
  });

  assert.equal(typeof callbacks?.onUtterance, "function");
  return { ...callbacks, effects, currentRef, voiceRef, sp };
}

test("chat A results cannot affect chat B before effect cleanup", () => {
  const f = fixture();
  f.currentRef.current = "chat-b";
  f.sp.speakingText = "Chat B is being read aloud";
  f.sp.isPaused = true;

  // The old listener still exists during the render-to-cleanup gap.
  f.onInterim("old audio");
  f.onUtterance("Consilium, open settings");

  assert.deepEqual(f.effects, []);
});

test("Voice-off rejects results before effect cleanup", () => {
  const f = fixture();
  f.voiceRef.current = false;
  f.sp.speakingText = "A reply is being read aloud";
  f.sp.isPaused = true;

  f.onInterim("old audio");
  f.onUtterance("Consilium, open settings");

  assert.deepEqual(f.effects, []);
});

test("the active conversation still accepts a recognized utterance", () => {
  const f = fixture();
  f.onInterim("hello");
  f.onUtterance("hello");

  assert.deepEqual(
    f.effects.filter(([kind]) => kind === "send"),
    [["send", "chat-a", "hello"]],
  );
  assert.deepEqual(
    f.effects.filter(([kind]) => kind === "command"),
    [["command", "hello"]],
  );
});

test("an active conversation can still interrupt playback", () => {
  const f = fixture();
  f.sp.speakingText = "A reply is being read aloud";

  f.onInterim("please stop");
  f.onUtterance("please stop");

  assert.ok(f.effects.some(([kind]) => kind === "pause"));
  assert.ok(f.effects.some(([kind]) => kind === "stop"));
  assert.deepEqual(
    f.effects.filter(([kind]) => kind === "send"),
    [["send", "chat-a", "please stop"]],
  );
});


test("chat A errors cannot affect chat B before effect cleanup", () => {
  const f = fixture();
  f.currentRef.current = "chat-b";
  f.onError("Microphone disconnected");
  assert.deepEqual(f.effects, []);
});

test("Voice-off rejects errors before effect cleanup", () => {
  const f = fixture();
  f.voiceRef.current = false;
  f.onError("Transcription failed");
  assert.deepEqual(f.effects, []);
});

for (const message of [
  "Microphone permission denied",
  "Microphone disconnected",
  "Transcription failed",
]) {
  test(`active listener reports recoverable failure: ${message}`, () => {
    const f = fixture();
    f.onError(message);
    assert.deepEqual(f.effects, [["dictation-error", message]]);
  });
}
