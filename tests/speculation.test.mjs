import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { compared, hits, pending, WAYS } from "../src/features/speculation/speculation.mjs";

const speed = (fresh, repeated) => ({ fresh, repeated, guessed: 10, right: 4, at_ms: 1 });

test("a way is compared with no guessing, and a slower one is called slower", () => {
  assert.equal(compared({ text: speed(20, 40) }, "text"), null, "without the other measurement nothing is claimed");
  const speeds = { off: speed(20, 20), text: speed(20.4, 40), model: speed(12, 15) };
  assert.deepEqual(compared(speeds, "text"), { tone: "good", text: "About as fast on new text, 100% faster where it repeats text." });
  assert.deepEqual(compared(speeds, "model"), { tone: "bad", text: "40% slower on new text, 25% slower where it repeats text." });
  assert.equal(compared({ off: speed(20, 20), text: speed(10, 40) }, "text").tone, "info");
  assert.equal(compared(speeds, "off"), null);
  assert.equal(hits({ guessed: 0, right: 0 }), "nothing was guessed");
  assert.equal(hits(speed(1, 1)), "4 of 10 guessed tokens were right");
});

test("a choice the server does not run with yet is never shown as in use", () => {
  const choice = { way: "model", draft: "/a", ahead: 8 };
  assert.match(pending({ on: false, running: null, choice }), /next start/);
  assert.match(pending({ on: true, running: null, choice }), /not known/);
  assert.match(pending({ on: true, running: { ...choice, draft: "/b" }, choice }), /earlier choice/);
  assert.match(pending({ on: true, running: { way: "off", draft: "", ahead: 8 }, choice }), /earlier choice/);
  assert.equal(pending({ on: true, running: choice, choice }), "");
  assert.equal(pending({ on: true, running: { way: "text", draft: "", ahead: 8 }, choice: { way: "text", draft: "", ahead: 2 } }), "");
});

test("the window and the engine know the same ways, and only a server on this computer is measured", () => {
  const rust = readFileSync(new URL("../src-tauri/src/speculation.rs", import.meta.url), "utf8");
  assert.deepEqual(rust.match(/pub enum Way \{([^}]*)\}/)[1].replace(/#\[default\]/, "").match(/\w+/g).map((name) => name.toLowerCase()), Object.keys(WAYS));
  assert.match(rust, /"127\.0\.0\.1" \| "localhost" \| "\[::1\]"/);
  const power = readFileSync(new URL("../src-tauri/src/localpower.rs", import.meta.url), "utf8");
  assert.match(power, /cmd\.envs\(crate::speculation::variables\(launcher\)\);/);
});
