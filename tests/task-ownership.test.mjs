import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { taskOwnership } from "../src/task-ownership.mjs";

let seq = 0;
const human = (id, to = []) => ({ id, seq: ++seq, kind: "message", sender: "human", to, text: id });
const reply = (id, sender) => ({ id, seq: ++seq, kind: "message", sender, to: [], text: id });
const seen = (sender, ...messages) => ({ id: `seen-${++seq}`, seq, kind: "seen", sender, to: [], text: "", seen: messages });
const plain = (map) => Object.fromEntries(map);

test("a message sent while its AI is still answering an earlier one is marked as next, not as being worked on", () => {
  // The reported case: Claude was handed the first message, then a second one was sent to it.
  const events = [human("fix-updates", ["claude"]), seen("claude", "fix-updates"), human("add-tool", ["claude"])];
  assert.deepEqual(plain(taskOwnership(events, ["claude"])), {
    "fix-updates": { working: ["claude"], queued: [] },
    "add-tool": { working: [], queued: ["claude"] },
  });
  // Once the second message is handed over, the line moves to it.
  events.push(reply("done", "claude"), seen("claude", "add-tool"));
  assert.deepEqual(plain(taskOwnership(events, ["claude"])), { "add-tool": { working: ["claude"], queued: [] } });
});

test("each AI is placed by its own receipt and by the messages addressed to it", () => {
  const events = [
    human("everyone"), seen("gpt", "everyone"), seen("claude", "everyone"),
    human("only-gpt", ["gpt"]), seen("gpt", "only-gpt"),
    human("only-gemini", ["gemini"]),
  ];
  assert.deepEqual(plain(taskOwnership(events, ["gpt", "claude", "gemini"])), {
    "only-gpt": { working: ["gpt"], queued: [] },
    // A later message for another AI is not waiting for Claude.
    everyone: { working: ["claude"], queued: [] },
    // Gemini has no receipt yet: it is starting on the newest message addressed to it.
    "only-gemini": { working: ["gemini"], queued: [] },
  });
});

test("without receipts the line stays under the newest message, as before", () => {
  const events = [human("first"), reply("answer", "gpt"), human("second")];
  assert.deepEqual(plain(taskOwnership(events, ["gpt", "claude"])), { second: { working: ["gpt", "claude"], queued: [] } });
  // An AI answering a message addressed to someone else (a stand-in) still gets a line.
  assert.deepEqual(plain(taskOwnership([human("for-gpt", ["gpt"])], ["claude"])), { "for-gpt": { working: ["claude"], queued: [] } });
});

test("nothing is shown when no AI is working or no human message exists", () => {
  assert.equal(taskOwnership([human("first")], []).size, 0);
  assert.equal(taskOwnership([reply("note", "gpt")], ["gpt"]).size, 0);
});

test("the transcript draws ownership from receipts under every message that has it", () => {
  const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
  assert.match(app, /taskOwnership\(events, thinkingKey \? thinkingKey\.split\(","\) : \[\]\)/);
  assert.match(app, /ownership=\{busy \? ownershipByMessage\.get\(e\.id\) : undefined\}/);
  assert.match(app, /e\.sender === "human" && ownership && \(\s*<TaskOwnership ids=\{ownership\.working\} queued=\{ownership\.queued\}/);
  assert.match(app, /<span>takes this next<\/span>/);
  assert.doesNotMatch(app, /latestHumanMessage/);
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(css, /\.task-ownership \.task-pill-queued \{\s+border-style: dashed;/);
});
