import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { draftParts, draftsOfTurn, withDraft, withoutDraft } from "../src/live-drafts.mjs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const draft = (agent, text, conversation = "c") => ({ conversation, agent, text });

test("a draft grows, ends with its message, and stays in its own conversation", () => {
  let now = withDraft({}, "c", draft("claude", "The loop"));
  now = withDraft(now, "c", draft("gpt", "I agree"));
  now = withDraft(now, "c", draft("claude", "The loop stops"));
  assert.deepEqual(now, { claude: "The loop stops", gpt: "I agree" });
  assert.equal(withDraft(now, "c", draft("claude", "elsewhere", "other")), now);
  assert.equal(withDraft(now, "c", draft("gpt", "I agree")), now, "nothing new draws nothing");
  assert.deepEqual(withDraft(now, "c", draft("claude", "")), { gpt: "I agree" }, "an empty text takes it back");
  assert.deepEqual(withoutDraft(now, "gpt"), { claude: "The loop stops" });
  assert.equal(withoutDraft(now, "human"), now);
});

test("an AI that is no longer answering is no longer writing", () => {
  const now = { claude: "The loop", gpt: "I agree" };
  assert.deepEqual(draftsOfTurn(now, { state: "running", agents: ["gpt"] }), { gpt: "I agree" });
  assert.equal(draftsOfTurn(now, { state: "running", agents: ["gpt", "claude"] }), now);
  assert.deepEqual(draftsOfTurn(now, { state: "idle", agents: [] }), {});
});

test("text and code show as they are written, and what acts waits for the finished message", () => {
  const tick = "```";
  assert.deepEqual(draftParts(`Run this:\n\n${tick}bash\nnpm te`), [
    { kind: "text", text: "Run this:" },
    { kind: "code", text: "npm te", lang: "bash" },
  ]);
  const parts = draftParts(`Two cards.\n${tick}widget\n{"type":"chart"}\n${tick}\nand\n${tick}widget\n{"ty`);
  assert.deepEqual(parts, [
    { kind: "text", text: "Two cards." },
    { kind: "drawn", text: "Drawing a card", closed: true },
    { kind: "text", text: "and" },
    { kind: "drawn", text: "Drawing a card", closed: false },
  ]);
  assert.deepEqual(draftParts(`${tick}mcp\n{"server":"no`), [{ kind: "drawn", text: "Asking for a tool", closed: false }]);
  assert.deepEqual(draftParts("  indented\n\n\n"), [{ kind: "text", text: "  indented" }]);
});

test("the draft view offers nothing to press, and the engine sends drafts to the window only", () => {
  const view = read("src/LiveDrafts.tsx");
  assert.doesNotMatch(view.slice(0, view.indexOf("export function LiveRepliesSwitch")), /<button|onClick|CommandBox|WidgetCard|dangerouslySetInnerHTML/);
  const lib = read("src-tauri/src/lib.rs");
  const send = lib.slice(lib.indexOf("fn draft(&self, draft: &engine::AgentDraft)"));
  assert.match(send.slice(0, send.indexOf("\n    }")), /^[^{]*\{\s*self\.1\.draft\(draft\);\s*let _ = self\.0\.emit\(DRAFT, draft\);$/);
  assert.match(lib, /const DRAFT: &str = "consilium:\/\/draft";/);
  assert.match(read("src/api.ts"), /listen<AgentDraft>\("consilium:\/\/draft"/);
  // The switch reaches a command that exists, in the app and in the demo.
  assert.match(read("src/api.ts"), /setLiveReplies: .*invoke<void>\("set_live_replies"/);
  assert.match(lib, /^ {12}set_live_replies,$/m);
  assert.match(read("src/demo.ts"), /setLiveReplies: async/);
});
