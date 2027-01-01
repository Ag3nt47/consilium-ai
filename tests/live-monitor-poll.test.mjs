import assert from "node:assert/strict";
import test from "node:test";
import { createMonitorPollers } from "../src/features/live-monitor/poll.mjs";

function harness() {
  const timers = new Map();
  let next = 0;
  const clock = {
    setTimeout(run, delay) { const id = ++next; timers.set(id, { run, delay }); return id; },
    clearTimeout(id) { timers.delete(id); },
  };
  const fire = async (delay) => {
    const entries = [...timers].filter(([, timer]) => timer.delay === delay);
    assert.ok(entries.length, `expected a ${delay}ms timer`);
    for (const [id, timer] of entries) { timers.delete(id); timer.run(); }
    await new Promise(setImmediate);
  };
  return { clock, fire, timers };
}

test("connector failure does not hide peer updates and each source retries independently", async () => {
  const h = harness(), results = [], calls = { link: 0, tools: 0 };
  let failTools = true;
  const stop = createMonitorPollers({
    link: async () => ({ peers: [{ node_id: `n${++calls.link}`, connected: true }] }),
    tools: async () => { calls.tools++; if (failTools) throw new Error("connector unavailable"); return { servers: [] }; },
  }, result => results.push(result), h.clock, 5, () => true);
  await new Promise(setImmediate);
  assert.equal(results.filter(result => result.source === "link" && result.ok).length, 1);
  assert.deepEqual(results.find(result => result.source === "tools"), { source: "tools", ok: false, error: "connector unavailable" });
  await h.fire(5);
  assert.equal(calls.link, 2);
  assert.equal(calls.tools, 2);
  failTools = false;
  await h.fire(5);
  assert.ok(results.some(result => result.source === "tools" && result.ok));
  stop();
});

test("hidden windows defer reads and a stopped poller ignores late results", async () => {
  const h = harness(), results = [], pending = [];
  let visible = false;
  const stop = createMonitorPollers({
    link: () => new Promise(resolve => pending.push(() => resolve({ peers: [] }))),
    tools: async () => ({ servers: [] }),
  }, result => results.push(result), h.clock, 5, () => visible);
  await new Promise(setImmediate);
  assert.equal(pending.length, 0);
  assert.equal(results.length, 0);
  visible = true;
  await h.fire(5);
  assert.equal(pending.length, 1);
  stop();
  pending[0]();
  await new Promise(setImmediate);
  assert.equal(results.filter(result => result.source === "link").length, 0);
});

test("a hanging source does not prevent the other source from polling", async () => {
  const h = harness(), results = [], link = new Promise(() => {}), calls = { tools: 0 };
  const stop = createMonitorPollers({ link: () => link, tools: async () => ({ servers: [++calls.tools] }) }, result => results.push(result), h.clock, 5, () => true);
  await new Promise(setImmediate);
  assert.equal(results.length, 1);
  await h.fire(5);
  assert.equal(calls.tools, 2);
  assert.equal(results.filter(result => result.source === "tools").length, 2);
  stop();
});
