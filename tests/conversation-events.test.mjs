import assert from "node:assert/strict";
import { test } from "node:test";
import { mergeConversationEvent, mergeConversationEvents, orderConversationEvents } from "../src/conversation-events.mjs";

const message = { id: "message", conversation: "chat", seq: 1, sender: "human", kind: "message",
  text: "A shared document", source_event: "ev:origin/message", requests: [], attachments: [] };
const file = { name: "document.txt", path: "/conversation/document.txt", size: 4, kind: "text" };

test("reconnected files appear on the original message while its actions and identity stay unchanged", () => {
  const original = [message];
  const result = mergeConversationEvent(original, { ...message, attachments: [file], requests: ["unrelated action"] });
  assert.equal(result.length, 1);
  assert.deepEqual(result[0], { ...message, attachments: [file] });
  assert.deepEqual(original, [message]);
  assert.equal(mergeConversationEvent(result, { ...result[0] }), result, "a replay makes no duplicate or extra update");
  assert.equal(mergeConversationEvent(result, message), result, "an old empty payload never discards recovered files");
});

test("a changed message reusing an ID cannot replace files on another message", () => {
  for (const changed of [{ conversation: "other" }, { seq: 2 }, { sender: "claude" },
    { kind: "system" }, { text: "different" }, { source_event: "ev:other/message" }]) {
    const original = [message];
    assert.equal(mergeConversationEvent(original, { ...message, ...changed, attachments: [file] }), original);
  }
});

test("new messages still append once and repeated history stays in its original order", () => {
  const next = { ...message, id: "next", seq: 2 };
  assert.deepEqual(mergeConversationEvent([message], next), [message, next]);
  const original = [message, next];
  assert.equal(mergeConversationEvent(original, message), original);
});

test("offline messages are inserted by their original time with a stable source tie-break", () => {
  const earlier = { ...message, id: "local-a", source_event: "ev:pc/origin-a", seq: 4, ts: 100 };
  const later = { ...message, id: "local-b", source_event: "ev:mac/origin-b", seq: 1, ts: 300 };
  const middle = { ...message, id: "local-c", source_event: "ev:pc/origin-c", seq: 5, ts: 200 };
  assert.deepEqual(
    mergeConversationEvent([earlier, later], middle).map((event) => event.id),
    ["local-a", "local-c", "local-b"],
  );
  assert.deepEqual(
    orderConversationEvents([{ ...later, ts: 100 }, earlier]).map((event) => event.id),
    ["local-a", "local-b"],
  );
});

test("live and catch-up merges keep a zero-time run attached to its same-time anchor", () => {
  const anchor = { ...message, id: "anchor", source_event: "ev:pc/b", seq: 1, ts: 300 };
  const zero = { ...message, id: "zero", source_event: "ev:pc/z", seq: 2, ts: 0 };
  const sibling = { ...message, id: "sibling", source_event: "ev:pc/a", seq: 3, ts: 300 };
  const ids = (events) => events.map((event) => event.id);

  assert.deepEqual(ids(mergeConversationEvent([anchor, zero], sibling)), ["sibling", "anchor", "zero"]);
  assert.deepEqual(ids(mergeConversationEvents([anchor], [sibling, zero])), ["sibling", "anchor", "zero"]);
  assert.deepEqual(
    ids(mergeConversationEvents([{ ...anchor, source_event: "ev:pc/a" }], [{ ...sibling, source_event: "ev:pc/b" }, zero])),
    ["anchor", "zero", "sibling"],
  );
});

test("missing and zero timestamps produce a total order around different journal times", () => {
  const leading = { ...message, id: "leading", seq: 1 };
  const lateTime = { ...message, id: "late-time", seq: 2, ts: 300 };
  const zero = { ...message, id: "zero", seq: 3, ts: 0 };
  const earlyTime = { ...message, id: "early-time", seq: 4, ts: 100 };
  assert.deepEqual(
    orderConversationEvents([lateTime, zero, earlyTime, leading]).map((event) => event.id),
    ["leading", "early-time", "late-time", "zero"],
  );
});

test("a durable peer ordering repair moves an existing message without losing its ID or actions", () => {
  const anchor = { ...message, id: "A", seq: 3, ts: 300, source_event: "ev:owner/b" };
  const sibling = { ...message, id: "B", seq: 1, ts: 300, source_event: "ev:owner/a" };
  const stale = { ...message, id: "Z", seq: 2, ts: 60_000, source_event: "ev:owner/z", requests: ["original"] };
  const repaired = { ...stale, source_order: { time: 0, anchor: { source: "ev:owner/b", time: 300 }, run: 1 } };
  const liveReply = { ...message, id: "reply", source_event: "ev:owner/reply", seq: 4, ts: 400 };
  const open = mergeConversationEvent([sibling, stale, anchor], liveReply);
  const current = mergeConversationEvents(open, [repaired, liveReply]);
  assert.deepEqual(current.map((event) => event.id), ["B", "A", "Z", "reply"]);
  assert.deepEqual(current[2].requests, ["original"]);
  assert.equal(mergeConversationEvents(current, [stale]), current, "legacy replay retains the authoritative order");
});
