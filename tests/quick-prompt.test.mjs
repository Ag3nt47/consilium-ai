import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { promptKey, receiveQuickPrompt } from "../src/quick-prompt.mjs";

function composer(initial = "") {
  return {
    text: initial,
    focused: false,
    get() { return this.text; },
    set(value) { this.text = value; },
    focus() { this.focused = true; },
  };
}

test("the default shortcut focuses the existing draft without modifying it", () => {
  const box = composer("my draft  ");
  assert.equal(receiveQuickPrompt(box, null), null);
  assert.equal(box.text, "my draft  ");
  assert.ok(box.focused);
});

test("accepting a quick prompt keeps the latest draft byte for byte, including indentation", () => {
  const box = composer("my draft");
  const note = { id: "a", text: "one\ntwo" };
  box.text += "\n    ";
  assert.equal(receiveQuickPrompt(box, note), "a");
  assert.equal(box.text, "my draft\n    \n\none\ntwo");
  assert.ok(box.focused);
  assert.equal(receiveQuickPrompt(box, { ...note, id: "retry" }), "retry");
  assert.equal(box.text, "my draft\n    \n\none\ntwo");
});

test("only accepted text gets a receipt and an empty composer gets no extra lines", () => {
  const box = composer();
  const note = { id: "a", text: "one\ntwo" };
  assert.equal(receiveQuickPrompt(null, note), null);
  assert.equal(receiveQuickPrompt(box, { id: "b", text: " \n" }), null);
  assert.equal(receiveQuickPrompt(box, { text: "no id" }), null);
  assert.equal(box.text, "");
  assert.equal(receiveQuickPrompt(box, note), "a");
  assert.equal(box.text, note.text);
  assert.equal(receiveQuickPrompt(box, note), "a");
  assert.equal(box.text, note.text);
});

test("Enter adds, Escape cancels, composition, repeats and modified Enter are left alone", () => {
  assert.equal(promptKey({ key: "Enter" }), "add");
  assert.equal(promptKey({ key: "Escape" }), "cancel");
  for (const flag of ["shiftKey", "ctrlKey", "altKey", "metaKey", "repeat", "isComposing"]) {
    assert.equal(promptKey({ key: "Enter", [flag]: true }), null);
  }
  assert.equal(promptKey({ key: "Enter", keyCode: 229 }), null);
  assert.equal(promptKey({ key: "Escape", isComposing: true }), null);
});

test("the detached editor starts without the main app, cannot send and gets no main capability", () => {
  const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
  const entry = read("src/main.tsx");
  assert.match(entry, /getCurrentWebview\(\).label === "quick-prompt"[\s\S]*return;[\s\S]*import\("\.\/App"\)/);
  assert.deepEqual([...read("src/QuickPrompt.tsx").matchAll(/invoke\("([^"]+)"/g)].map((m) => m[1]), ["finish_quick_prompt"]);
  assert.deepEqual(JSON.parse(read("src-tauri/capabilities/default.json")).webviews, ["main"]);
  assert.match(read("src/App.tsx"), /if \(!e\.repeat\) onSend\(\)/);
  assert.match(read("src-tauri/src/lib.rs"), /primary \| Modifiers::ALT\), Code::Space/);
});
