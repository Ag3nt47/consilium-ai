import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { markDeleted, mergeConversationEvent, mergeConversationEvents } from "../src/conversation-events.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const event = (id, seq) => ({ id, seq, conversation: "c", sender: "human", kind: "message", text: id, attachments: [] });

test("a history batch arriving after a deletion does not show the message again", () => {
  const kept = event("retract-kept", 1);
  markDeleted("retract-gone");
  const merged = mergeConversationEvents([kept], [event("retract-gone", 2), event("retract-new", 3)]);
  assert.deepEqual(merged.map((e) => e.id), ["retract-kept", "retract-new"]);
  assert.deepEqual(mergeConversationEvent([kept], event("retract-gone", 2)).map((e) => e.id), ["retract-kept"]);
});

test("deletions from a linked computer reach the open chat", () => {
  assert.match(lib, /emit\("consilium:\/\/retracted", &deleted\)/);
  assert.match(api, /listen<DeletedMessage>\("consilium:\/\/retracted"[\s\S]*?markDeleted\(msg\.payload\.id\)/);
  assert.match(app, /onRetracted\(\(deleted\) => \{[\s\S]*?previous\.filter\(\(event\) => event\.id !== deleted\.id\)/);
});

test("deleting here also blocks late batches", () => {
  assert.match(app, /markDeleted\(e\.id\); setEvents\(\(prev\) => prev\.filter/);
});
test("a deletion landing while a snapshot read is pending is dropped from that snapshot", () => {
  const loaded = [event("stale-gone", 1), event("stale-kept", 2)];
  markDeleted("stale-gone");
  assert.deepEqual(mergeConversationEvents(loaded, [event("stale-new", 3)]).map((e) => e.id), ["stale-kept", "stale-new"]);
  assert.deepEqual(mergeConversationEvents(loaded, []).map((e) => e.id), ["stale-kept"]);
  assert.deepEqual(mergeConversationEvent(loaded, event("stale-kept", 2)).map((e) => e.id), ["stale-kept"]);
  assert.match(app, /mergeConversationEvents\(loaded,/);
});