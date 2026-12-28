import test from "node:test";
import assert from "node:assert/strict";
import { manualKeys, pollCommandKeys, runTracked } from "../src/command-runs.mjs";
import { hiddenFromTray } from "../src/tray-filter.mjs";

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}

const key = "same-event#0";
const flush = () => new Promise((resolve) => setImmediate(resolve));

for (const [a, b, first, rejected] of [
  ["A", "B", 0, false],
  ["A", "B", 1, false],
  ["A", "B", 0, true],
  ["A", "B", 1, true],
  ["A", "A", 1, true],
]) {
  test("independent manual runs " + [a, b, first, rejected].join(" "), async () => {
    let runs = [];
    const update = (change) => { runs = change(runs); };
    const requests = [deferred(), deferred()];
    const owners = [a, b];
    const promises = owners.map((owner, index) =>
      runTracked(update, owner, key, () => requests[index].promise));
    assert.equal(runs.length, 2);
    assert.equal(manualKeys(runs, "unrelated").size, 0);
    if (rejected) {
      requests[first].reject(new Error("rejected"));
      await assert.rejects(promises[first], /rejected/);
    } else {
      requests[first].resolve();
      await promises[first];
    }
    const second = 1 - first;
    assert.equal(runs.length, 1);
    assert.ok(manualKeys(runs, owners[second]).has(key));
    if (a !== b) assert.equal(manualKeys(runs, owners[first]).size, 0);
    requests[second].resolve();
    await promises[second];
    assert.equal(runs.length, 0);
  });
}

test("older polling result cannot replace newer state", async () => {
  const requests = [];
  let tick;
  let visible = [];
  const clock = {
    setInterval(fn) { tick = fn; return 1; },
    clearInterval() {},
  };
  const stop = pollCommandKeys("A", (conversation) => {
    assert.equal(conversation, "A");
    const request = deferred();
    requests.push(request);
    return request.promise;
  }, (keys) => { visible = keys; }, 2000, clock);
  const later = tick();
  requests[1].resolve(["new#0"]);
  await later;
  requests[0].resolve(["old#0"]);
  await flush();
  assert.deepEqual(visible, ["new#0"]);
  stop();
});

test("switching conversations discards the previous poll", async () => {
  const a = deferred();
  const b = deferred();
  let visible = [];
  const clock = { setInterval() { return 1; }, clearInterval() {} };
  const read = (id) => id === "A" ? a.promise : b.promise;
  const accept = (keys) => { visible = keys; };
  const stopA = pollCommandKeys("A", read, accept, 2000, clock);
  stopA();
  const stopB = pollCommandKeys("B", read, accept, 2000, clock);
  b.resolve(["B#0"]);
  await flush();
  a.resolve(["A#0"]);
  await flush();
  assert.deepEqual(visible, ["B#0"]);
  stopB();
});

test("manual runs cannot expose another conversation's auto-run in the tray", () => {
  const runs = [{ conversation: "A", key }];
  const backend = new Set([key]);
  assert.equal(hiddenFromTray(key, backend, manualKeys(runs, "A")), false);
  assert.equal(hiddenFromTray(key, backend, manualKeys(runs, "B")), true);
});
