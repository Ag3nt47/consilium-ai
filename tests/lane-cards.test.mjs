// What the decision and heat map cards work out, beside the rules every kind is held to
// (extra-cards.test.mjs), and that the AIs are told of the kinds in words the cards agree with.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { decision, ranked } from "../src/cards/decision.mjs";
import { heatmap, range } from "../src/cards/heatmap.mjs";
import { network } from "../src/cards/network.mjs";
import { actionEvent, parseWidget } from "../src/genui.mjs";

const card = (kind, data = kind.example) => parseWidget(JSON.stringify({ widget_id: "c", type: kind.type, version: 1, title: "T", lifecycle_state: "ready", source_run_id: "r", data })).widget;

test("other weights change the order, and none at all is no order", () => {
  const { data } = card(decision);
  assert.deepEqual(ranked(data).map(({ option, score }) => [option.id, score]), [["db", 7.875], ["file", 6.25]]);
  assert.deepEqual(ranked(data, { cost: 10, speed: 0 }).map(({ option }) => option.id), ["file", "db"]);
  assert.deepEqual(ranked(data, { cost: 0, speed: 0 }).map(({ score }) => score), [0, 0]);
  assert.deepEqual(actionEvent(card(decision), "choose", { option: "db", weights: { cost: 1, speed: 2 } }).payload, { option: "db", weights: { cost: 1, speed: 2 } });
});

test("a heat map measures between its ends", () => {
  const { low, high, part } = range(card(heatmap).data);
  assert.deepEqual([low, high, part(1), part(8), part(4.5)], [1, 8, 0, 1, 0.5]);
  assert.equal(range({ ...card(heatmap).data, low: 0, high: 4 }).part(8), 1);
  assert.equal(range({ rows: [{ values: [3, null] }], low: null, high: null }).part(3), 1);
});

test("the guide in the engine says what each card says of itself", () => {
  const guide = readFileSync(new URL("../src-tauri/src/more_cards.txt", import.meta.url), "utf8");
  for (const kind of [decision, heatmap, network]) assert.ok(guide.includes(kind.guidance), kind.type);
});
