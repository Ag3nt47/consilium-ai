import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { sourceParser } from "../scripts/parse-source.mjs";
import { createAgentReadyScheduler } from "../src/usage-ready-refresh.mjs";

// Execute the actual App lifecycle effect, including the Promise refs shared with refreshAgents.
const ts = sourceParser();
const text = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const ast = ts.createSourceFile("App.tsx", text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
let effect;
function visit(node) {
  if (ts.isCallExpression(node) && node.expression.getText(ast) === "useEffect"
      && node.arguments[0]?.getText(ast).includes("const scheduler = createAgentReadyScheduler")) effect = node;
  ts.forEachChild(node, visit);
}
visit(ast);
assert.ok(effect, "App must mount one reset scheduler");
const js = ts.transpileModule(effect.getText(ast), { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const mount = new Function("useEffect", "createAgentReadyScheduler", "agentReadyScheduler", "agentsRef",
  "agentRefreshRef", "usageRefreshRef", "refreshAgents", js);
const deferred = () => {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
};
const START = 1_000_000;
const agents = [{ id: "claude", member: true, usage: { remaining_percent: 0,
  windows: [{ remaining_percent: 0, resets_at: START + 10_000 }] } }];

function harness(status = null, usage = null) {
  let now = START;
  let count = 0;
  let serial = 0;
  let cleanup;
  const timers = new Map();
  const agentsRef = { current: agents };
  const statusRef = { current: status };
  const usageRef = { current: usage };
  const schedulerRef = { current: null };
  const freshUsage = deferred();
  const refresh = async () => {
    count++;
    usageRef.current = freshUsage.promise;
  };
  mount((fn) => { cleanup = fn(); }, (fn) => createAgentReadyScheduler(fn, {
    now: () => now,
    setTimer(fn, delay) { const id = ++serial; timers.set(id, { at: now + delay, fn }); return id; },
    clearTimer(id) { timers.delete(id); },
  }), schedulerRef, agentsRef, statusRef, usageRef, refresh);
  const settle = async () => { for (let i = 0; i < 30; i++) await Promise.resolve(); };
  return {
    schedulerRef, freshUsage, settle,
    get calls() { return count; },
    get timers() { return timers.size; },
    stop() { cleanup(); },
    recover() {
      agentsRef.current = [{ ...agents[0], usage: { remaining_percent: 80, windows: [] } }];
      schedulerRef.current?.update(agentsRef.current);
    },
    async advance(ms) {
      const end = now + ms;
      for (;;) {
        const pending = [...timers].sort((a, b) => a[1].at - b[1].at)[0];
        if (!pending || pending[1].at > end) break;
        timers.delete(pending[0]);
        now = pending[1].at;
        void pending[1].fn();
        await settle();
      }
      now = end;
      await settle();
    },
  };
}

test("App waits for old status and usage, then waits for a genuinely fresh usage probe", async () => {
  const oldStatus = deferred();
  const oldUsage = deferred();
  const h = harness(oldStatus.promise, oldUsage.promise);
  await h.advance(15_000);
  assert.equal(h.calls, 0);
  oldStatus.resolve();
  await h.settle();
  assert.equal(h.calls, 0);
  oldUsage.resolve();
  await h.settle();
  assert.equal(h.calls, 1);
  await h.advance(90_000);
  assert.equal(h.calls, 1, "fresh usage is still in flight; do not overlap probes");
  h.recover();
  h.freshUsage.resolve();
  await h.settle();
  await h.advance(90_000);
  assert.equal(h.calls, 1);
  assert.equal(h.timers, 0);
  h.stop();
});

test("App cleanup while waiting for an old request prevents a new probe", async () => {
  const oldUsage = deferred();
  const h = harness(null, oldUsage.promise);
  await h.advance(15_000);
  h.stop();
  oldUsage.resolve();
  await h.settle();
  await h.advance(90_000);
  assert.equal(h.calls, 0);
  assert.equal(h.schedulerRef.current, null);
  assert.equal(h.timers, 0);
});

test("App cleanup during fresh usage prevents late completion rearming", async () => {
  const h = harness();
  await h.advance(15_000);
  assert.equal(h.calls, 1);
  h.stop();
  h.freshUsage.resolve();
  await h.settle();
  await h.advance(90_000);
  assert.equal(h.calls, 1);
  assert.equal(h.schedulerRef.current, null);
  assert.equal(h.timers, 0);
});
