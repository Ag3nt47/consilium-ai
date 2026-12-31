import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  MIN_QUERY, flatResults, fold, highlightParts, messageElementId, searchLoaded, searchSummary, searchTerms,
} from "../src/conversation-search.mjs";

const chats = [
  { id: "b", title: "Budget", updated: 20 },
  { id: "a", title: "Trail guide", updated: 10 },
];
const events = {
  a: [
    { id: "a1", sender: "human", ts: 1, kind: "message", text: "Please check the GPS track for the Ridgeline Loop." },
    { id: "a2", sender: "claude", ts: 2, kind: "message", text: "The ridgeline loop track has 3 gaps near the summit." },
    { id: "a3", sender: "consilium", ts: 3, kind: "system", text: "loop note" },
  ],
  b: [{ id: "b1", sender: "human", ts: 4, kind: "message", text: "The loop in the build script never ends." }],
};
const eventsOf = (id) => events[id] ?? [];

test("a query is split into folded words without repeats, as the backend does", () => {
  assert.deepEqual(searchTerms("  Trail   MAP trail "), ["trail", "map"]);
  assert.deepEqual(searchTerms("a"), []);
  assert.deepEqual(searchTerms("   "), []);
  assert.deepEqual(searchTerms(undefined), []);
  assert.deepEqual(searchTerms("Ünïcode ÉTÉ"), ["ünïcode", "été"]);
  assert.equal(searchTerms("a b c d e f g h i j k").length, 8);
  assert.equal(MIN_QUERY, 2);
  // One character folds to one character, so marks never drift.
  for (const text of ["İstanbul", "ǅ", "ẞ", "K", "É😀é"]) assert.equal(Array.from(fold(text)).length, Array.from(text).length, text);
});

test("the two halves agree on the constants that shape a result", () => {
  const rust = readFileSync(new URL("../src-tauri/src/search.rs", import.meta.url), "utf8");
  const js = readFileSync(new URL("../src/conversation-search.mjs", import.meta.url), "utf8");
  for (const name of ["MIN_QUERY", "MAX_QUERY", "MAX_TERMS", "PER_CONVERSATION", "MAX_SHOWN", "SNIPPET", "LEAD"]) {
    const inRust = rust.match(new RegExp(`const ${name}: usize = (\\d+);`))?.[1];
    const inJs = js.match(new RegExp(`const ${name} = (\\d+);`))?.[1];
    assert.ok(inRust, `${name} in search.rs`);
    assert.equal(inJs, inRust, name);
  }
});

test("a message must hold every word; notes are not searched", () => {
  const found = searchLoaded(chats, eventsOf, "LOOP gaps");
  assert.equal(found.messages, 1);
  assert.deepEqual(found.groups.map((g) => g.conversation), ["a"]);
  assert.equal(found.groups[0].hits[0].event, "a2");

  const both = searchLoaded(chats, eventsOf, "loop");
  assert.equal(both.messages, 3);
  assert.deepEqual(both.groups.map((g) => g.conversation), ["b", "a"]);
  assert.deepEqual(both.groups[1].hits.map((h) => h.event), ["a2", "a1"]);

  assert.deepEqual(searchLoaded(chats, eventsOf, "x"), { groups: [], messages: 0, partial: false });
  const title = searchLoaded(chats, eventsOf, "budget");
  assert.equal(title.groups[0].title_match, true);
  assert.equal(title.groups[0].total, 0);
});

test("the words found are marked, whatever their case, and overlaps are one run", () => {
  assert.deepEqual(highlightParts("The Ridgeline Loop", ["loop", "ridge"]), [
    { text: "The ", hit: false }, { text: "Ridge", hit: true }, { text: "line ", hit: false }, { text: "Loop", hit: true },
  ]);
  assert.deepEqual(highlightParts("abcd", ["abc", "bcd"]), [{ text: "abcd", hit: true }]);
  assert.deepEqual(highlightParts("café ÉTÉ", ["été"]), [{ text: "café ", hit: false }, { text: "ÉTÉ", hit: true }]);
  assert.deepEqual(highlightParts("plain", []), [{ text: "plain", hit: false }]);
  assert.deepEqual(highlightParts("", ["x"]), []);
  // Text is data: markup in a message stays text.
  assert.equal(highlightParts("<b>loop</b>", ["loop"]).map((p) => p.text).join(""), "<b>loop</b>");
});

test("a long message is shown as one line around the first word found", () => {
  const long = `${"intro ".repeat(40)}\n\nThe   track has gaps near the summit.\n${"tail ".repeat(80)}`;
  const [hit] = searchLoaded([{ id: "x", title: "X", updated: 1 }], () => [{ id: "x1", sender: "human", ts: 1, kind: "message", text: long }], "summit").groups[0].hits;
  assert.ok(hit.snippet.startsWith("…") && hit.snippet.endsWith("…"), hit.snippet);
  assert.ok(hit.snippet.includes("gaps near the summit. tail"), hit.snippet);
  assert.ok(!/\s{2}|\n/.test(hit.snippet));
  assert.ok(Array.from(hit.snippet).length <= 182);
});

test("results walk as one list and are summed up in plain words", () => {
  const both = searchLoaded(chats, eventsOf, "loop");
  assert.deepEqual(flatResults(both).map((r) => `${r.kind}:${r.event ?? r.conversation}`), [
    "conversation:b", "message:b1", "conversation:a", "message:a2", "message:a1",
  ]);
  assert.deepEqual(flatResults(null), []);
  assert.equal(searchSummary(both), "3 messages in 2 conversations");
  assert.equal(searchSummary(searchLoaded(chats, eventsOf, "gaps")), "1 message in 1 conversation");
  assert.equal(searchSummary(searchLoaded(chats, eventsOf, "budget")), "1 conversation by title");
  assert.equal(searchSummary(searchLoaded(chats, eventsOf, "zzzz")), "Nothing found");
  assert.match(searchSummary({ ...both, partial: true }), /Not every conversation was read in time/);
  const many = { groups: [{ hits: [{}, {}], total: 9 }], messages: 9, partial: false };
  assert.equal(searchSummary(many), "9 messages in 1 conversation, newest 2 shown");
  assert.equal(messageElementId("abc"), "msg-abc");
});
