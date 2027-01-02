import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { promptKey, createQuickPromptReceiver, quickPromptKeys, quickPromptOffer } from "../src/quick-prompt.mjs";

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
  const receiveQuickPrompt = createQuickPromptReceiver();
  const box = composer("my draft  ");
  assert.equal(receiveQuickPrompt(box, null), null);
  assert.equal(box.text, "my draft  ");
  assert.ok(box.focused);
});

test("accepting a quick prompt keeps the latest draft byte for byte, including indentation", () => {
  const receiveQuickPrompt = createQuickPromptReceiver();
  const box = composer("my draft");
  const note = { id: "a", text: "one\ntwo" };
  box.text += "\n    ";
  assert.equal(receiveQuickPrompt(box, note), "a");
  assert.equal(box.text, "my draft\n    \n\none\ntwo");
  assert.ok(box.focused);
  assert.equal(receiveQuickPrompt(box, note), "a");
  assert.equal(box.text, "my draft\n    \n\none\ntwo");
});

test("only accepted text gets a receipt and an empty composer gets no extra lines", () => {
  const receiveQuickPrompt = createQuickPromptReceiver();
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

test("two separate identical notes are both added, but a retry never follows a different chat", () => {
  const receive = createQuickPromptReceiver();
  const first = composer("existing");
  const note = { id: "a", text: "repeat this" };
  assert.equal(receive(first, note), "a");
  const second = composer("different conversation");
  assert.equal(receive(second, note), "a");
  assert.equal(second.text, "different conversation");
  assert.equal(receive(first, { ...note, id: "b" }), "b");
  assert.equal(first.text, "existing\n\nrepeat this\n\nrepeat this");
  first.set("edited draft");
  assert.equal(receive(first, note), "a");
  assert.equal(first.text, "edited draft");
  assert.equal(receive(first, { ...note, text: "different text" }), null);
  assert.equal(first.text, "edited draft");
});

test("only an unchanged retry keeps its offer id; opening again or editing creates a new one", () => {
  let count = 0;
  const makeId = () => String(++count);
  const first = quickPromptOffer(null, "draft", makeId);
  assert.equal(first.id, "1");
  assert.strictEqual(quickPromptOffer(first, "draft", makeId), first);
  assert.equal(quickPromptOffer(first, "different", makeId).id, "2");
  assert.equal(quickPromptOffer(null, "draft", makeId).id, "3");
});

test("the receipt history is bounded and scoped to one main window session", () => {
  const receive = createQuickPromptReceiver(2);
  const box = composer();
  for (const id of ["1", "2", "3"]) assert.equal(receive(box, { id, text: id }), id);
  box.set("");
  assert.equal(receive(box, { id: "2", text: "2" }), "2");
  assert.equal(box.text, "");
  assert.equal(receive(box, { id: "1", text: "1" }), "1");
  assert.equal(box.text, "1");
  const newWindow = createQuickPromptReceiver();
  assert.equal(newWindow(box, { id: "2", text: "2" }), "2");
  assert.equal(box.text, "1\n\n2");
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

test("the floating editor keeps a held Enter until release, even if another keydown looks fresh", () => {
  const keys = quickPromptKeys();
  const enter = { key: "Enter", code: "Enter", target: {} };
  assert.equal(keys.press(enter), "hold");
  for (const repeat of [true, true, false, true]) {
    assert.equal(keys.press({ ...enter, repeat }), "hold");
  }
  assert.equal(keys.release(enter), true);
  assert.equal(keys.release(enter), false);
  assert.equal(keys.press({ ...enter, repeat: true }), "hold");
  assert.equal(keys.release(enter), false, "a repeat cannot start a new transfer");
});

test("blur, interruption, composition or a different key or control disarm quick add", () => {
  const keys = quickPromptKeys();
  const enter = { key: "Enter", code: "Enter", target: {} };
  for (const change of [{ code: "NumpadEnter" }, { target: {} }, { shiftKey: true },
    { isComposing: true }, { keyCode: 229 }, { ctrlKey: true }]) {
    keys.press(enter);
    assert.equal(keys.release({ ...enter, ...change }), false);
    assert.equal(keys.release(enter), false);
  }
  keys.press(enter);
  keys.reset();
  assert.equal(keys.release(enter), false);
  keys.press(enter);
  assert.equal(keys.press({ key: "Escape" }), "cancel");
  assert.equal(keys.release(enter), false);
  for (const change of [{ shiftKey: true }, { isComposing: true }, { keyCode: 229 }]) {
    assert.equal(keys.press({ ...enter, ...change }), null);
    assert.equal(keys.release(enter), false);
  }
});

test("the detached editor starts without the main app, cannot send and gets no main capability", () => {
  const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
  const entry = read("src/main.tsx");
  assert.match(entry, /getCurrentWebview\(\).label === "quick-prompt"[\s\S]*return;[\s\S]*import\("\.\/App"\)/);
  assert.deepEqual([...read("src/QuickPrompt.tsx").matchAll(/invoke\("([^"]+)"/g)].map((m) => m[1]), ["finish_quick_prompt"]);
  assert.deepEqual(JSON.parse(read("src-tauri/capabilities/default.json")).webviews, ["main"]);
  assert.match(read("src/App.tsx"), /if \(!e\.repeat\) onSend\(\)/);
  assert.match(read("src/App.tsx"), /e\.nativeEvent\.isComposing && e\.nativeEvent\.keyCode !== 229/);
  assert.match(read("src/App.tsx"), /createQuickPromptReceiver\(\);\s*onQuickSummon/);
  assert.match(read("src/QuickPrompt.tsx"), /id: pending\?\.id \?\? null/);
  assert.match(read("src-tauri/src/quick_prompt.rs"), /state\.reserve\(&id\)\?/);
});

test("the registered platform shortcut agrees with Settings and the quick summon guide", () => {
  const read = (path) => readFileSync(new URL("../" + path, import.meta.url), "utf8");
  const native = read("src-tauri/src/lib.rs");
  assert.match(native, /let shortcut = quick_summon_shortcut\(cfg!\(target_os = "macos"\)\)/);
  assert.match(native, /if macos \{\s*Modifiers::SUPER \| Modifiers::ALT \| Modifiers::SHIFT\s*\} else \{\s*Modifiers::CONTROL \| Modifiers::ALT\s*\};\s*Shortcut::new\(Some\(modifiers\), Code::Space\)/);
  assert.ok(read("src/App.tsx").includes('OS === "mac" ? "Command+Option+Shift" : "Ctrl+Alt"}+Space'));
  const guide = read("docs/QUICK_PROMPT.md");
  assert.match(guide, /\*\*Command\+Option\+Shift\+Space\*\* on macOS/);
  assert.match(guide, /\*\*Ctrl\+Alt\+Space\*\* on Windows or Linux/);
});
