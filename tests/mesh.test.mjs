import assert from "node:assert/strict";
import test from "node:test";
import { CARD_RESERVE, poolFit, usableCards } from "../src/features/mesh/pool.mjs";
import { latencies, median } from "../src/features/workers/latency.mjs";

const card = (gb) => ({ name: `${gb} GB card`, total_mb: gb * 1024, free_mb: gb * 1024 + CARD_RESERVE, celsius: null, watts: null });
const fleet = [
  { id: "a", name: "studio", cards: [card(8), card(8)] },
  { id: "b", name: "office", cards: [card(12)] },
  { id: "c", name: "quiet", cards: null },
  { id: "d", name: "old driver", cards: [{ ...card(99), free_mb: null }] },
];
const fit = (gb) => poolFit(fleet, gb * 1024);

test("a model goes onto as few cards and computers as hold it", () => {
  assert.deepEqual(fit(6).parts.map((part) => part.card), ["8 GB card"], "the smallest card that holds it");
  assert.equal(fit(10).kind, "card");
  assert.equal(fit(10).parts[0].computerName, "office");
  const two = fit(15);
  assert.deepEqual([two.kind, two.parts.map((part) => part.computer)], ["computer", ["a", "a"]]);
  const split = fit(25);
  assert.equal(split.kind, "split");
  assert.equal(split.parts.reduce((sum, part) => sum + part.share, 0), 25 * 1024, "nothing is lost in rounding");
  assert.ok(split.parts.every((part) => part.share <= part.usable));
});

test("what a computer does not say is named and never counted as room", () => {
  assert.equal(fit(1).total, 28 * 1024);
  assert.deepEqual(fit(1).unknown, ["quiet", "old driver"]);
  const none = fit(30);
  assert.deepEqual([none.kind, none.missing, none.parts], ["none", 2 * 1024, []]);
  assert.equal(fit(Number.NaN).kind, "ask");
  assert.deepEqual(usableCards([{ id: "x", name: "full", cards: [{ ...card(8), free_mb: CARD_RESERVE }] }]), []);
});

test("cold and warm starts are compared by what really gave a result", () => {
  const one = (warm, first_ms, took_ms, end = "done") => ({ at: 1, warm, end, first_ms, took_ms });
  const jobs = [{ agent: "claude", steps: [
    { result: "saved", tries: [one(false, 6_000, 60_000)] },
    { result: "saved", tries: [one(true, 900, 1, "stalled"), one(true, 2_000, 30_000)] },
    { result: "saved", tries: [one(true, null, 50_000)] },
    { result: null, tries: [one(true, null, null, "working")] },
  ] }];
  assert.deepEqual(latencies(jobs), [{ agent: "claude", cold: 1, warm: 2, coldFirst: 6_000, warmFirst: 2_000, coldTook: 60_000, warmTook: 40_000 }]);
  assert.equal(median([]), null);
  assert.deepEqual(latencies([]), []);
});
