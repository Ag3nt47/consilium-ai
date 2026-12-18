import test from "node:test";
import assert from "node:assert/strict";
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
