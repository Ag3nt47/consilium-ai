import assert from "node:assert/strict";
import test from "node:test";
import { costAt, nextEstimate, parseLimits, sharedTokenWarning, showCost } from "../src/features/spend-limits/cost.mjs";

const parse = (fields) => parseLimits({ all: "", money: "", each: {}, read: {}, written: {}, ...fields }, (id) => id.toUpperCase());
const reply = (money, others) => ({ money, local: false, over: null, read: 200, written: 350, from_answers: 4, ...others });

test("a partial estimate names its coverage and never treats missing history or prices as free", () => {
  const unknown = [reply(null), reply(null, { from_answers: 0, read: null, written: null })];
  assert.match(nextEstimate(unknown, true), /No cost estimate/);
  assert.match(nextEstimate([...unknown, reply(0.00123)], true), /subtotal for 1 of 3 cloud AIs at saved prices is 0.00123/);
  assert.match(nextEstimate([...unknown, reply(0)], true), /subtotal for 1 of 3 cloud AIs at saved prices is 0.00/);
  assert.match(nextEstimate([reply(0.003), reply(0.012)], true), /total for 2 of 2 cloud AIs at saved prices is 0.015/);
});

test("estimates exclude local models and only exclude over-limit AIs while limits are on", () => {
  const held = reply(2, { over: "Limit reached" }), local = reply(3, { local: true });
  assert.equal(nextEstimate([held, local], true), "");
  assert.match(nextEstimate([held, local, reply(0.5)], true), /one cloud AI at saved prices is 0.50/);
  assert.match(nextEstimate([held, local, reply(0.5)], false), /2 of 2 cloud AIs at saved prices is 2.50/);
});

test("one answer per cloud AI can reach the shared cap even if each answer fits alone", () => {
  const rows = [reply(null), reply(null)];
  assert.equal(sharedTokenWarning(rows, true, 899, 2000), "");
  assert.equal(sharedTokenWarning(rows, true, 900, 2000),
    "The next replies could reach the shared 24-hour limit. Estimated use is 1,100 tokens with 1,100 left.");
  assert.match(sharedTokenWarning(rows, true, 1000, 2000), /1,100 tokens with 1,000 left/);
});

test("only eligible cloud AIs count and missing token history stays visible", () => {
  const excluded = [reply(1, { local: true }), reply(2, { over: "Limit reached" })];
  const unknown = [reply(1, { from_answers: 0 }), reply(1, { read: null }), reply(1, { written: null })];
  const rows = [...excluded, ...unknown, reply(null, { read: 0 })];
  assert.equal(sharedTokenWarning(rows, true, 649, 1000), "");
  assert.equal(sharedTokenWarning(rows, true, 650, 1000),
    "The next replies could reach the shared 24-hour limit. Estimated use is 350 tokens with 350 left. Estimates cover 1 of 4 eligible cloud AIs.");
  assert.equal(sharedTokenWarning([...excluded, ...unknown], true, 999, 1000), "");
});

test("no forecast warning when limits are off, unset or already reached", () => {
  const rows = [reply(1)];
  assert.equal(sharedTokenWarning(rows, false, 800, 1000), "");
  for (const limit of [null, 800, 799]) assert.equal(sharedTokenWarning(rows, true, 800, limit), "");
});

test("read and written prices are per million, zero stays visible and small positive costs never display as free", () => {
  const used = { read: 610_000, written: 31_000 };
  assert.equal(costAt(used), null);
  assert.equal(costAt(used, { read: 2, written: 4 }), 1.344);
  assert.equal(showCost(costAt(used, { read: 0, written: 0 })), "0.00");
  assert.equal(showCost(0.00000001), "<0.000001");
  assert.equal(showCost(0.000001), "0.000001");
  for (const bad of [null, undefined, -1, NaN, Infinity, "0"]) {
    assert.equal(showCost(bad), "Unknown");
    assert.match(nextEstimate([reply(bad)], false), /No cost estimate/);
  }
});

test("saving keeps limits for absent AIs, accepts zero prices and removes blank entries", () => {
  const saved = parse({
    all: "2,500,000", each: { other: "999", removed: " " }, money: "1,50",
    read: { other: "0", model: "0.000001", removed: "" }, written: { other: "1000000", model: "2,5" },
  });
  assert.equal(saved.all, 2_500_000);
  assert.equal(saved.money, 1.5);
  assert.deepEqual({ ...saved.each }, { other: 999 });
  assert.deepEqual({ ...saved.prices }, { other: { read: 0, written: 1_000_000 }, model: { read: 0.000001, written: 2.5 } });
  assert.equal(parse({}).money, null);
});

test("saving rejects zero caps, malformed numbers, incomplete prices and a money limit without prices", () => {
  for (const bad of ["0", "2.5", "1,00", "-5", "NaN", "abc"]) {
    assert.throws(() => parse({ all: bad }), /shared token limit/);
    assert.throws(() => parse({ each: { model: bad } }), /MODEL's token limit/);
  }
  for (const bad of ["1e10", "1000000.1", "0.0000001", "Infinity", "-1"]) {
    assert.throws(() => parse({ money: bad }), /money limit/);
    assert.throws(() => parse({ read: { model: bad }, written: { model: "1" } }), /MODEL's read price/);
    assert.throws(() => parse({ read: { model: "1" }, written: { model: bad } }), /MODEL's write price/);
  }
  assert.throws(() => parse({ money: "0" }), /greater than zero/);
  assert.throws(() => parse({ money: "5" }), /price for at least one AI/);
  assert.throws(() => parse({ read: { model: "0" } }), /MODEL needs both prices/);
  assert.throws(() => parse({ written: { model: "0" } }), /MODEL needs both prices/);
});
