import assert from "node:assert/strict";
import test from "node:test";
import { keepSame, sameContent, sameProps } from "../src/same-content.mjs";

test("lookups worked out again are the same when they hold the same entries", () => {
  assert.ok(sameContent(new Map([["a:1", "approved"], ["b:2", "denied"]]), new Map([["b:2", "denied"], ["a:1", "approved"]])));
  assert.ok(sameContent(new Set(["x#0", "y#1"]), new Set(["y#1", "x#0"])));
  assert.ok(sameContent({ prompts: new Map([["e#0", "success"]]), outputs: new Set(["e"]) }, { prompts: new Map([["e#0", "success"]]), outputs: new Set(["e"]) }));
  assert.ok(sameContent([{ agent: "gpt", ts: 5 }], [{ agent: "gpt", ts: 5 }]));
  assert.ok(sameContent({ working: ["gpt"], queued: [] }, { working: ["gpt"], queued: [] }));
  assert.ok(sameContent(undefined, undefined));
  assert.ok(sameContent(Number.NaN, Number.NaN));
});

test("any difference a message could show is a difference", () => {
  assert.equal(sameContent(new Map([["a:1", "approved"]]), new Map([["a:1", "denied"]])), false);
  assert.equal(sameContent(new Map([["a:1", "approved"]]), new Map([["a:2", "approved"]])), false);
  assert.equal(sameContent(new Map([["a:1", undefined]]), new Map([["b:1", undefined]])), false);
  assert.equal(sameContent(new Map(), new Map([["a:1", "approved"]])), false);
  assert.equal(sameContent(new Set(["x#0"]), new Set(["x#1"])), false);
  assert.equal(sameContent(new Set(["x#0"]), new Map([["x#0", true]])), false);
  assert.equal(sameContent([{ agent: "gpt", ts: 5 }], [{ agent: "gpt", ts: 6 }]), false);
  assert.equal(sameContent([{ agent: "gpt", ts: 5 }], [{ agent: "gpt", ts: 5 }, { agent: "claude", ts: 6 }]), false);
  assert.equal(sameContent(["gpt", "claude"], ["claude", "gpt"]), false, "the order of a list is shown");
  assert.equal(sameContent({ outcome: undefined }, {}), false);
  assert.equal(sameContent({ a: 1 }, { b: 1 }), false);
  assert.equal(sameContent([], {}), false);
  assert.equal(sameContent(null, {}), false);
  assert.equal(sameContent("1", 1), false);
});

test("functions and class instances are the same only when they are the same object", () => {
  const run = () => undefined;
  assert.ok(sameContent({ run }, { run }));
  assert.equal(sameContent({ run: () => undefined }, { run: () => undefined }), false);
  assert.equal(sameContent(new Date(5), new Date(5)), false);
});

test("values nested deeper than the lookups go are treated as different, never as equal", () => {
  const deep = (value) => ({ a: { b: { c: { d: { e: value } } } } });
  assert.equal(sameContent(deep(1), deep(1)), false);
});

test("an unchanged lookup keeps its identity and a changed one is replaced", () => {
  const before = new Map([["a:1", "approved"]]);
  assert.equal(keepSame(before, new Map([["a:1", "approved"]])), before);
  const changed = new Map([["a:1", "approved"], ["b:1", "denied"]]);
  assert.equal(keepSame(before, changed), changed);
});

test("a row stays as drawn only when every property is unchanged", () => {
  const event = { id: "e" };
  const answered = new Map();
  const row = { event, answered, seen: [{ agent: "gpt", ts: 5 }], armed: false };
  assert.ok(sameProps(row, { ...row }, ["seen"]));
  assert.ok(sameProps(row, { ...row, seen: [{ agent: "gpt", ts: 5 }] }, ["seen"]), "a list named for comparison by content");
  assert.equal(sameProps(row, { ...row, seen: [{ agent: "gpt", ts: 5 }] }), false, "any other list by identity");
  assert.equal(sameProps(row, { ...row, seen: [{ agent: "gpt", ts: 5 }, { agent: "claude", ts: 6 }] }, ["seen"]), false);
  assert.equal(sameProps(row, { ...row, event: { id: "e" } }, ["seen"]), false, "an updated message is drawn again");
  assert.equal(sameProps(row, { ...row, answered: new Map() }, ["seen"]), false);
  assert.equal(sameProps(row, { ...row, armed: true }, ["seen"]), false);
  assert.equal(sameProps(row, { ...row, extra: 1 }, ["seen"]), false);
  assert.equal(sameProps({ ...row, extra: 1 }, row, ["seen"]), false);
});
