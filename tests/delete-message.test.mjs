import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("only the human's own messages get a delete button", () => {
  assert.match(app, /e\.sender === "human" && current && \(\s*<button[\s\S]*?className=\{`msg-delete/);
});

test("deleting takes a second click before anything is removed", () => {
  const button = app.slice(app.indexOf('className={`msg-delete'), app.indexOf("</button>", app.indexOf('className={`msg-delete')));
  assert.match(button, /onClick=\{\(\) => deleteMessage\(e\)\}/);
  assert.match(app, /deleteMessage=\{rowDelete\}/);
  const handler = app.slice(app.indexOf("const rowDelete = useLatestCallback("), app.indexOf("\n  });", app.indexOf("const rowDelete = useLatestCallback(")));
  assert.match(handler, /if \(armedDelete !== e\.id\) \{ setArmedDelete\(e\.id\); return; \}/);
  assert.ok(handler.indexOf("setArmedDelete(e.id)") < handler.indexOf("api.removeMessage"));
  assert.ok(handler.includes("api.removeMessage"));
});

test("the button reaches the registered backend command", () => {
  assert.match(api, /removeMessage: \(id: string, event: string\) => invoke<void>\("delete_message", \{ id, event \}\)/);
  assert.match(lib, /\n\s+delete_message,\n/);
});

test("the delete button stays out of the way until hovered, focused or armed", () => {
  assert.match(css, /\.msg-delete \{[^}]*opacity: 0;/);
  assert.match(css, /\.msg:hover \.msg-delete,\s*\.msg-delete:focus-visible,\s*\.msg-delete\.armed \{\s*opacity: 1;/);
});
