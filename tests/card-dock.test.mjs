import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { MOST, folded, keyOf, moved, readDock, toggled } from "../src/features/card-dock/dock.mjs";

const card = (id, conversation = "c1") => ({ conversation, id, folded: false });

test("a dock is read back without what is not a card", () => {
  assert.deepEqual(readDock(null), []);
  assert.deepEqual(readDock("{"), []);
  assert.deepEqual(readDock('{"a":1}'), []);
  assert.deepEqual(readDock(JSON.stringify([card("a"), card("a"), { ...card("b"), folded: true, source: "<x>" }, { id: "c" }, card("<img>"), null])), [card("a"), { ...card("b"), folded: true }]);
});

test("the same name in two conversations is two cards", () => {
  const dock = toggled(toggled([], card("a")), card("a", "c2"));
  assert.equal(dock.length, 2);
  assert.deepEqual(toggled(dock, card("a")), [card("a", "c2")]);
});

test("a full dock takes nothing more, but still lets go", () => {
  const dock = Array.from({ length: MOST }, (_, at) => card(`n${at}`));
  assert.equal(toggled(dock, card("more")), null);
  assert.equal(toggled(dock, dock[3]).length, MOST - 1);
});

test("a card moves one place and folds, and the ends stay put", () => {
  const dock = [card("a"), card("b")];
  assert.deepEqual(moved(dock, keyOf(dock[1]), -1).map((one) => one.id), ["b", "a"]);
  assert.equal(moved(dock, keyOf(dock[0]), -1), dock);
  assert.deepEqual(folded(dock, keyOf(dock[1])).map((one) => one.folded), [false, true]);
});

test("a docked card is judged by its own conversation, not by the open one", () => {
  const code = readFileSync(new URL("../src/WidgetCard.tsx", import.meta.url), "utf8");
  assert.equal(code.match(/useContext\(Away\)\?\.index \?\? open|away\?\.index \?\? open/g)?.length, 2, "the card and the dashboard in it");
  assert.match(code, /if \(away && away\.conversation !== hubConversation\) return told\(await dispatchElsewhere\(away\.conversation/);
});
