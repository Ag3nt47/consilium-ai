import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the composer's Stop holds the chat, and only turning Discuss off ends a turn without that", () => {
  const app = read("src/App.tsx");
  assert.match(app, /<StopButton/);
  assert.equal(app.match(/api\.stop\(/g).length, 1, "a new use of the plain stop would let the AIs start again");
  assert.match(read("src/api.ts"), /invoke<StopState>\("stop_chat", \{ id, everywhere \}\)/);
  assert.match(read("src-tauri/src/lib.rs"), /stop_chat,\s+chat_stop_state,/);
});

test("every way a turn starts passes the gate Stop closes", () => {
  const engine = read("src-tauri/src/engine.rs").replace(/\r\n/g, "\n");
  const begin = engine.slice(engine.indexOf("    fn begin_from("));
  assert.ok(begin.indexOf("self.held(&pending.conversation)") < begin.indexOf("running.get("), "asked before anything else");
});
