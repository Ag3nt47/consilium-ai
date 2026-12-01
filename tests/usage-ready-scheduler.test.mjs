import test from "node:test";
import assert from "node:assert/strict";
import { createAgentReadyScheduler, RESET_GRACE_MS, MAX_WAIT_MS } from "../src/usage-ready-refresh.mjs";

const START = 1_000_000;
const zero = (id, reset) => ({ id, member: true, usage: { remaining_percent: 0,
  windows: [{ label: "limit", remaining_percent: 0, resets_at: reset }] } });

function harness(initial, onRefresh = () => {}) {
  let now = START;
  let calls = 0;
  let serial = 0;
  const timers = new Map();
  const scheduler = createAgentReadyScheduler(() => { calls++; return onRefresh(scheduler); }, {
    now: () => now,
    setTimer(fn, delay) { const id = ++serial; timers.set(id, { at: now + delay, fn }); return id; },
    clearTimer(id) { timers.delete(id); },
  });
  scheduler.update(initial);
  return {
    scheduler,
    get calls() { return calls; },
    get timers() { return timers.size; },
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        const pending = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
        if (!pending || pending[1].at > end) break;
        timers.delete(pending[0]);
        now = pending[1].at;
        await pending[1].fn();
      }
      now = end;
    },
    async resumeAt(time) {
      now = time;
      const pending = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
      if (!pending) return;
      timers.delete(pending[0]);
      await pending[1].fn();
    },
  };
}

test("refreshes at reset plus grace, never before", async () => {
  const h = harness([zero("claude", START + 10_000)]);
  await h.advance(10_000 + RESET_GRACE_MS - 1);
  assert.equal(h.calls, 0);
  await h.advance(1);
  assert.equal(h.calls, 1);
});

test("later AI reset cannot postpone the already-due AI's retry", async () => {
  const agents = [zero("claude", START + 10_000), zero("gemini", START + 3600_000)];
  const h = harness(agents, (s) => { s.update(agents.map((a) => ({ ...a }))); });
  await h.advance(90_000);
  assert.equal(h.calls, 2);
});

test("rejected status requests cannot end the timer chain", async () => {
  const h = harness([zero("claude", START + 10_000)], () => Promise.reject(Error("offline")));
  await h.advance(90_000);
  assert.equal(h.calls, 2);
});

test("clearing an expired later bench does not restart retries for the same stale usage", async () => {
  const a = zero("claude", START + 10_000);
  a.benched_until = START + 20_000;
  const h = harness([a], (s) => {
    s.update([{ ...a, benched_until: null }]);
  });
  await h.advance(25_000);
  assert.equal(h.calls, 1, "no immediate duplicate probe when the expired bench disappears");
  await h.advance(59_999);
  assert.equal(h.calls, 1);
  await h.advance(1);
  assert.equal(h.calls, 2);
  await h.advance(6 * 60_000);
  assert.equal(h.calls, 6, "bench removal cannot replenish the retry budget");
});

test("five retries count probes, not split status/usage renders", async () => {
  const agents = [zero("claude", START + 10_000)];
  const h = harness(agents, (s) => {
    s.update(agents.map((a) => ({ ...a })));
    s.update(agents.map((a) => ({ ...a, usage: { ...a.usage } })));
  });
  await h.advance(7 * 60_000);
  assert.equal(h.calls, 6);
  assert.equal(h.timers, 0);
  h.scheduler.update(agents);
  await h.advance(60_000);
  assert.equal(h.calls, 6, "ordinary updates cannot replenish an exhausted retry budget");
});

test("cached zero reading with an already-passed reset gets an immediate check", async () => {
  const h = harness([zero("claude", START - 60_000)]);
  await h.advance(0);
  assert.equal(h.calls, 1);
});

test("successful recovery cancels further checks", async () => {
  const h = harness([zero("claude", START + 10_000)], (s) => {
    s.update([{ id: "claude", member: true, usage: { remaining_percent: 75 } }]);
  });
  await h.advance(10 * 60_000);
  assert.equal(h.calls, 1);
  assert.equal(h.timers, 0);
});

test("a stale zero reading losing its reset metadata retains the known retry", async () => {
  const h = harness([zero("claude", START + 10_000)], (s) => {
    s.update([{ id: "claude", member: true, usage: { remaining_percent: 0, windows: [] } }]);
  });
  await h.advance(90_000);
  assert.equal(h.calls, 2);
});

test("removing a member cancels its pending check", async () => {
  const a = zero("claude", START + 10_000);
  const h = harness([a]);
  h.scheduler.update([{ ...a, member: false }]);
  await h.advance(90_000);
  assert.equal(h.calls, 0);
  assert.equal(h.timers, 0);
});

test("stopping during a refresh prevents late completion from rearming it", async () => {
  let finish;
  const pending = new Promise((resolve) => { finish = resolve; });
  const h = harness([zero("claude", START + 10_000)], () => pending);
  const advance = h.advance(15_000);
  assert.equal(h.calls, 1);
  h.scheduler.stop();
  finish();
  await advance;
  await h.advance(90_000);
  assert.equal(h.calls, 1);
  assert.equal(h.timers, 0);
});

test("a new reset gets its own retry budget after the previous one is spent", async () => {
  const h = harness([zero("claude", START - 1)]);
  await h.advance(6 * 60_000);
  assert.equal(h.calls, 6);
  h.scheduler.update([zero("claude", START + 8 * 60_000)]);
  await h.advance(9 * 60_000);
  assert.equal(h.calls, 12);
});

test("stop cancels pending checks and ignores updates", async () => {
  const h = harness([zero("claude", START + 10_000)]);
  h.scheduler.stop();
  h.scheduler.update([zero("claude", START - 1)]);
  await h.advance(10 * 60_000);
  assert.equal(h.calls, 0);
  assert.equal(h.timers, 0);
});

test("nonmembers and an exhausted model with whole-plan allowance do not trigger probes", () => {
  const a = zero("claude", START + 10_000);
  const b = zero("gpt", START + 10_000);
  a.member = false;
  b.usage.overall = { remaining_percent: 50, windows: [] };
  const h = harness([a, b]);
  assert.equal(h.timers, 0);
});

test("long reset waits replan without probing before due time", async () => {
  const h = harness([zero("claude", START + 2 * MAX_WAIT_MS)]);
  await h.advance(MAX_WAIT_MS);
  assert.equal(h.calls, 0);
  await h.advance(MAX_WAIT_MS + RESET_GRACE_MS);
  assert.equal(h.calls, 1);
});

test("waking the computer after a reset performs one probe, not a backlog burst", async () => {
  const h = harness([zero("claude", START + 10_000)]);
  await h.resumeAt(START + 3_600_000);
  assert.equal(h.calls, 1);
  await h.advance(59_999);
  assert.equal(h.calls, 1);
  await h.advance(1);
  assert.equal(h.calls, 2);
});

test("remaining AI reset still fires after the first AI exhausts its retries", async () => {
  const h = harness([zero("claude", START + 10_000), zero("gemini", START + 3600_000)]);
  await h.advance(10 * 60_000);
  assert.equal(h.calls, 6);
  await h.advance(51 * 60_000);
  assert.equal(h.calls, 7);
});

test("each staggered AI retains all five retries when status requests fail", async () => {
  const h = harness([zero("claude", START + 10_000), zero("gemini", START + 3600_000)],
    () => Promise.reject(Error("offline")));
  await h.advance(67 * 60_000);
  assert.equal(h.calls, 12, "both AIs receive one due probe plus five retries");
  assert.equal(h.timers, 0);
});

test("a bench-only reset survives a render during its grace period", async () => {
  const agents = [{ id: "claude", member: true, usage: null, benched_until: START + 10_000 }];
  const h = harness(agents);
  await h.advance(11_000);
  h.scheduler.update(agents.map((a) => ({ ...a })));
  await h.advance(RESET_GRACE_MS - 1_000);
  assert.equal(h.calls, 1);
});

test("an elapsed cached bench gets checked after app startup", async () => {
  const h = harness([{ id: "claude", member: true, usage: null, benched_until: START - 10_000 }]);
  await h.advance(0);
  assert.equal(h.calls, 1);
});
