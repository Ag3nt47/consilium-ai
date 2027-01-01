import assert from "node:assert/strict";
import test from "node:test";
import { mergeConversationEvents } from "../src/conversation-events.mjs";
import { addedBefore, openInParts } from "../src/features/paged-chats/pages.mjs";

const event = (seq) => ({ id: `m${seq}`, seq, ts: 1_000 + seq, conversation: "c", sender: "human", kind: "message", text: `${seq}` });
const log = Array.from({ length: 1_000 }, (_, index) => event(index + 1));

function opening({ failAt = -1, firstSize = 50, size = 300, leaveAfter = Infinity, whole = async () => log } = {}) {
  const calls = [];
  let reads = 0;
  return {
    calls,
    run: () => openInParts({
      async readPart(before) {
        if (reads++ === failAt) throw new Error("this part cannot be read");
        const end = before ?? log.length, start = Math.max(0, end - (before === null ? firstSize : size));
        return { events: log.slice(start, end), earlier: start || null };
      },
      readAll: async () => { calls.push(["all"]); return whole(); },
      first: (events) => calls.push(["first", events]),
      rest: (events) => calls.push(["rest", events]),
      wanted: () => reads <= leaveAfter,
      pause: async () => {},
    }),
  };
}

test("the newest part comes first and the older ones together make the whole conversation", async () => {
  const one = opening();
  await one.run();
  assert.deepEqual(one.calls.map(([what]) => what), ["first", "rest"]);
  assert.equal(one.calls[0][1].length, 50);
  assert.deepEqual([...one.calls[1][1], ...one.calls[0][1]], log);
  const short = opening({ firstSize: 5_000 });
  await short.run();
  assert.deepEqual(short.calls, [["first", log]], "a short conversation is one part");
});

test("a part that cannot be read is replaced by the whole conversation, never left out", async () => {
  for (const failAt of [0, 1, 3]) {
    const one = opening({ failAt });
    await one.run();
    assert.deepEqual(one.calls.at(-1), [failAt ? "rest" : "first", log]);
  }
  await assert.rejects(opening({ failAt: 0, whole: async () => { throw new Error("no log"); } }).run(), /no log/);
});

test("a conversation the person has left is not read to its start", async () => {
  const one = opening({ leaveAfter: 2 });
  await one.run();
  assert.deepEqual(one.calls.map(([what]) => what), ["first"]);
});

test("what is drawn stays the same when the older messages arrive", () => {
  // A message arrived live between the two parts, and the drawn part starts in the middle.
  const newest = [...log.slice(900), event(1_001)], after = mergeConversationEvents(log.slice(0, 900), newest), start = 30;
  assert.deepEqual(after, [...log, event(1_001)]);
  assert.deepEqual(after.slice(start + addedBefore(newest, after)), newest.slice(start));
  assert.equal(addedBefore([], after), 0);
});

test("invalid or repeated cursors fall back once without displaying partial older pages", async () => {
  for (const bad of [null, { events: null, earlier: null }, ...[10, 11, 0, -1, 1.5, "2", undefined, Infinity, NaN, Number.MAX_SAFE_INTEGER + 1].map(earlier => ({ events: [], earlier }))]) {
    const pages = [{ events: log.slice(20), earlier: 20 }, { events: log.slice(10, 20), earlier: 10 }, bad];
    const shown = [];
    let whole = 0, reads = 0;
    await openInParts({
      readPart: async () => pages[reads++],
      readAll: async () => { whole++; return log; },
      first: events => shown.push(events), rest: events => shown.push(events),
      wanted: () => true, pause: async () => {},
    });
    assert.equal(reads, 3);
    assert.equal(whole, 1);
    assert.deepEqual(shown, [log.slice(20), log]);
  }
});

test("an abandoned chat never starts a fresh full read after a page fails", async () => {
  for (const abandonAt of [0, 1, 2]) {
    let reads = 0, fallback = 0, shown = 0;
    await openInParts({
      async readPart() {
        reads++;
        if (reads === abandonAt) throw Error("page unavailable");
        return { events: log.slice(8), earlier: 8 };
      },
      readAll: async () => { fallback++; return log; },
      first: () => { shown++; }, rest: () => assert.fail("stale history"),
      wanted: () => reads < abandonAt, pause: async () => {},
    });
    assert.equal(reads, abandonAt);
    assert.equal(fallback, 0);
    assert.equal(shown, abandonAt === 2 ? 1 : 0);
  }
});

test("empty pages with decreasing offsets may precede visible older messages", async () => {
  const ranges = [
    { events: [log[2]], earlier: 8 },
    { events: [], earlier: 4 },
    { events: [log[0]], earlier: null },
  ];
  const shown = [];
  await openInParts({
    readPart: async () => ranges.shift(),
    readAll: () => assert.fail("a page with only retracted messages is valid"),
    first: events => shown.push(events), rest: events => shown.push(events),
    wanted: () => true, pause: async () => {},
  });
  assert.deepEqual(shown, [[log[2]], [log[0]]]);
});
