import test from "node:test";
import assert from "node:assert/strict";
import { followCommandProgress, pollCommandKeys } from "../src/command-runs.mjs";

function fixture(conversation, visible, receipts = new Set()) {
  let receive;
  let stops = 0;
  const completed = [];
  const posted = [];
  const stop = followCommandProgress(conversation, {
    subscribe(callback) {
      receive = callback;
      return () => { stops++; };
    },
    post(id, key, first) {
      visible.add(id);
      posted.push({ id, key, first });
    },
    tryFinish(id, key) {
      if (!receipts.has(key)) return false;
      completed.push(id);
      visible.delete(id);
      return true;
    },
    remove(id) { visible.delete(id); },
  });
  return { receive, stop, completed, posted, stops: () => stops };
}

test("switch removes running and receipt-pending entries before the next poll", () => {
  const visible = new Set(["unrelated"]);
  const a = fixture("A", visible);
  a.receive(["same#0", "pending#1"]);
  a.receive(["same#0"]);
  assert.equal(visible.size, 3);

  a.stop();
  assert.deepEqual([...visible], ["unrelated"]);
  assert.deepEqual(a.completed, []);

  // The new conversation has not returned a successful poll.
  const b = fixture("B", visible);
  assert.deepEqual([...visible], ["unrelated"]);
  a.stop();
  assert.equal(a.stops(), 1);
  b.stop();
});

test("late callbacks cannot post or finish an identical key in another chat", () => {
  const visible = new Set();
  const receipts = new Set();
  const a = fixture("A", visible, receipts);
  a.receive(["same#0"]);
  a.stop();

  const b = fixture("B", visible);
  b.receive(["same#0"]);
  assert.deepEqual([...visible], ["command:B:same#0"]);

  receipts.add("same#0");
  a.receive([]);
  a.receive(["same#0", "late#1"]);
  assert.deepEqual(a.completed, []);
  assert.equal(a.posted.length, 1);
  assert.deepEqual([...visible], ["command:B:same#0"]);
  b.stop();
});

test("a stopped subscription cannot affect a reopened conversation", () => {
  const visible = new Set();
  const old = fixture("A", visible);
  old.receive(["job#0"]);
  old.stop();

  const fresh = fixture("A", visible);
  fresh.receive(["job#0"]);
  old.receive([]);
  old.receive(["late#0"]);
  old.stop();
  assert.deepEqual([...visible], ["command:A:job#0"]);
  fresh.stop();
});

test("a transient missing key does not duplicate progress or completion", () => {
  const visible = new Set();
  const receipts = new Set();
  const a = fixture("A", visible, receipts);
  a.receive(["job#0"]);
  a.receive([]);
  a.receive(["job#0"]);
  assert.equal(a.posted.length, 1);
  assert.equal(a.posted[0].first, true);

  receipts.add("job#0");
  a.receive([]);
  a.receive([]);
  assert.deepEqual(a.completed, ["command:A:job#0"]);
  assert.equal(visible.size, 0);
  a.stop();
});

for (const mode of ["rejects", "stalls"]) {
  test("switch cleanup survives a first backend poll that " + mode, async () => {
    const visible = new Set(["unrelated"]);
    const a = fixture("A", visible);
    a.receive(["same#0", "pending#1"]);
    a.receive(["same#0"]);
    assert.equal(visible.size, 3);

    let tick;
    let release;
    let cleared = 0;
    const calls = [];
    const accepted = [];
    const pending = new Promise(resolve => { release = resolve; });
    const flush = () => new Promise(resolve => setImmediate(resolve));

    const clock = {
      setInterval(callback) {
        tick = callback;
        return 17;
      },
      clearInterval(token) {
        assert.equal(token, 17);
        cleared++;
      },
    };

    async function read(conversation) {
      calls.push(conversation);
      if (calls.length > 1) return ["same#0"];
      if (mode === "rejects") throw new Error("backend unavailable");
      return pending;
    }

    a.stop();
    assert.deepEqual([...visible], ["unrelated"]);

    const stop = followCommandProgress("B", {
      subscribe(receive) {
        return pollCommandKeys("B", read, keys => {
          accepted.push(keys);
          receive(keys);
        }, 100, clock);
      },
      post(id) { visible.add(id); },
      tryFinish() { assert.fail("Unexpected completion"); },
      remove(id) { visible.delete(id); },
    });

    try {
      assert.deepEqual([...visible], ["unrelated"]);
      await flush();
      assert.deepEqual(calls, ["B"]);
      assert.deepEqual(accepted, []);
      assert.deepEqual([...visible], ["unrelated"]);

      if (mode === "rejects") {
        await tick();
        assert.deepEqual(calls, ["B", "B"]);
        assert.deepEqual(accepted, [["same#0"]]);
        assert.deepEqual([...visible], ["unrelated", "command:B:same#0"]);
      }

      stop();
      assert.equal(cleared, 1);
      assert.deepEqual([...visible], ["unrelated"]);

      release(["late#0"]);
      await flush();
      assert.equal(accepted.length, mode === "rejects" ? 1 : 0);
      assert.deepEqual([...visible], ["unrelated"]);
    } finally {
      stop();
      release([]);
    }
    assert.equal(cleared, 1);
  });
}
