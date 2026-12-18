import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  computerControlLabel,
  deniedComputerControl,
  handledComputerControls,
  pendingComputerControls,
} from "../src/computer-control.mjs";

const event = {
  id: "control-1", seq: 2, sender: "gemini", kind: "message", via: null,
  text: 'Before\n```computer-control\n{"action":"press","control":"Settings","reason":"Open settings"}\n```',
};

test("shows the exact typed contents for human verification", () => {
  assert.deepEqual(computerControlLabel('{"action":"type_text","control":"Search","text":"example","reason":"Search the window"}'), {
    title: "Type into “Search”",
    detail: "“example” · Search the window",
  });
});

test("recognizes the inspect request produced by the local Qwen model", () => {
  assert.deepEqual(computerControlLabel('{"action":"inspect","reason":"List the controls in the synthetic test window"}'), {
    title: "Read window controls",
    detail: "List the controls in the synthetic test window",
  });
});

test("control blocks wait for a human even when other blocks exist", () => {
  const mixed = { ...event, text: `\`\`\`text\nnote\n\`\`\`\n${event.text}` };
  assert.deepEqual(pendingComputerControls([mixed], new Map(), 0), ["control-1#1"]);
  assert.deepEqual(pendingComputerControls([mixed], new Map(), 2), []);
});

test("a human receipt handles allow and deny", () => {
  const denied = { id: "human-1", seq: 3, sender: "human", kind: "message", text: deniedComputerControl("Gemini", "control-1", 0) };
  const handled = handledComputerControls([event, denied]);
  assert.equal(handled.get("control-1#0"), "denied");
  assert.deepEqual(pendingComputerControls([event, denied], handled, 0), []);
});

test("relayed actions never become runnable on the receiving computer", () => {
  assert.deepEqual(pendingComputerControls([{ ...event, via: "Windows PC" }], new Map(), 0), []);
  assert.deepEqual(pendingComputerControls([{ ...event, source_event: "peer-event" }], new Map(), 0), []);
});

test("Windows window control uses native selection, one-shot approval and scoped UI Automation", () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  const controller = read("../src-tauri/src/computer_control.rs");
  const adapter = read("../src-tauri/src/computer_control/windows.rs");
  const native = read("../src-tauri/src/window_control_windows.cpp");
  const app = read("../src-tauri/src/lib.rs");
  const ui = read("../src/App.tsx");
  assert.match(controller, /AVAILABLE: bool = cfg!\(any\(target_os = "macos", target_os = "windows"\)\)/);
  assert.match(ui, /WINDOW_CONTROL = \(OS === "mac" \|\| OS === "windows"\) && IN_APP/);
  assert.match(app, /peer_sync::is_mirror\(&id\)[\s\S]*?computer_control::take[\s\S]*?computer_control::mark_started[\s\S]*?computer_control::perform/);
  const implementation = adapter.slice(adapter.indexOf("pub async fn perform("));
  assert.match(implementation, /ActiveRequest::acquire[\s\S]*?on_main\(&window[\s\S]*?consilium_windows_control_choose[\s\S]*?spawn_blocking[\s\S]*?consilium_windows_control_prepare[\s\S]*?on_main\(&window[\s\S]*?consilium_windows_control_confirm[\s\S]*?spawn_blocking[\s\S]*?consilium_windows_control_perform/);
  assert.match(native, /TDF_NO_DEFAULT_RADIO_BUTTON/);
  assert.equal((native.match(/nDefaultButton = IDCANCEL/g) ?? []).length, 2);
  assert.match(native, /same_user_and_ordinary_integrity/);
  assert.match(native, /put_ConnectionTimeout\(250\)[\s\S]*?put_TransactionTimeout\(250\)/);
  assert.match(native, /!scan\.complete \|\| scan\.ambiguous \|\| !scan\.chosen \|\| scan\.chosen_id != request\.control_id/);
  assert.match(native, /UIA_InvokePatternId/);
  assert.match(native, /UIA_EditControlTypeId[\s\S]*?UIA_ValuePatternId/);
  assert.match(native, /get_CurrentValue\(&value\.value\)\) \|\| !value\.empty\(\)[\s\S]*?SetValue\(text\.value\)/);
  assert.doesNotMatch(native, /\b(?:SendInput|keybd_event|mouse_event|SetClipboardData|PostMessageW)\b/);
});
