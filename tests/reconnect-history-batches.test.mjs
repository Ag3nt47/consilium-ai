import assert from "node:assert/strict";
import { test } from "node:test";
import { mergeConversationEvents } from "../src/conversation-events.mjs";

const event = (seq) => ({ id: String(seq), seq, conversation: "chat", sender: "human", kind: "message",
  text: `message ${seq}`, requests: [], attachments: [] });

test("all 65 recovered messages appear when each page's final event arrived first", () => {
  let visible = [];
  const all = Array.from({ length: 65 }, (_, index) => event(index + 1));
  for (let offset = 0; offset < all.length; offset += 32) {
    const page = all.slice(offset, offset + 32);
    visible = mergeConversationEvents(visible, [page.at(-1)]);
    visible = mergeConversationEvents(visible, page);
  }
  assert.deepEqual(visible, all);
  assert.equal(mergeConversationEvents(visible, all), visible);
});

test("a late snapshot retains live messages and recovered attachments", () => {
  const snapshot = [event(1), event(2)];
  const file = { name: "evidence.txt", path: "/chat/evidence.txt", size: 4, kind: "text" };
  const live = [{ ...event(2), attachments: [file] }, event(3)];
  assert.deepEqual(mergeConversationEvents(snapshot, live), [event(1), live[0], event(3)]);
  assert.equal(snapshot.length, 2);
  assert.deepEqual(snapshot[1].attachments, []);
});

test("a repeated ID cannot replace message content or actions", () => {
  const original = [event(1)];
  const changed = { ...event(1), text: "changed", requests: ["unexpected"], attachments: [{ name: "bad" }] };
  assert.equal(mergeConversationEvents(original, [changed]), original);
});

test("a small repair against a long snapshot preserves message identity, ties and attachment rules", () => {
  const long = Array.from({ length: 20_000 }, (_, i) => ({ ...event(i + 1), ts: i + 1 }));
  const first = long[0], last = long.at(-1);
  const file = { name: "recovered.txt", path: "/chat/recovered.txt", size: 5, kind: "text" };
  assert.equal(mergeConversationEvents(long, []), long);
  assert.equal(mergeConversationEvents(long, [last, first, last]), long);
  const late = { ...event(21_000), ts: 50.5 };
  const changed = { ...last, text: "different", attachments: [file] };
  const result = mergeConversationEvents(long, [
    { ...first, attachments: [file] }, changed, late, late,
    { ...late, attachments: [file] }, { ...late, text: "different" },
  ]);
  assert.equal(result.length, long.length + 1);
  assert.deepEqual(result[0], { ...first, attachments: [file] });
  assert.deepEqual(result[50], { ...late, attachments: [file] });
  assert.equal(result[51], long[50]);
  assert.equal(result.at(-1), last);
  assert.deepEqual(first.attachments, []);
  assert.deepEqual(late.attachments, []);
});
