import assert from "node:assert/strict";
import { test } from "node:test";
import { validateSelection } from "../scripts/source-diagnostics.mjs";
import { createDiagnosticQueue } from "../src/source-diagnostic-queue.mjs";

// The privacy job runs without node_modules. Language-service cases run in the
// front-end job after npm ci, alongside the other source preflight tests.
test("the offline selection is limited to distinct files from one folder", () => {
  for (const name of ["../index.ts", "C:\\out.ts", "tests/out.ts", "x.py", "notes.md"]) {
    assert.throws(() => validateSelection([{ name, size: 100 }]), /single folder/);
  }
  assert.throws(() => validateSelection([{ name: "a.ts", size: 1 }, { name: "A.ts", size: 1 }]), /different name/);
  assert.throws(() => validateSelection(Array(17).fill({ name: "file.ts", size: 1 })), /1 to 16/);
});

function checker() {
  const requests = [];
  const results = [];
  const workers = [];
  const timers = new Map();
  let id = 0;
  const clock = {
    setTimeout(run, delay) { timers.set(++id, { run, delay }); return id; },
    clearTimeout(key) { timers.delete(key); },
  };
  function fire(wait) {
    const [key, timer] = [...timers].find(([, { delay }]) => delay === wait) ?? [];
    assert.ok(timer, "expected a timer for " + wait + " ms");
    timers.delete(key);
    timer.run();
  }
  const queue = createDiagnosticQueue(() => {
    const worker = {
      terminate() { this.stopped = true; },
      postMessage({ drafts }) {
        const reply = this.onmessage;
        requests.push({ text: drafts[0].text, finish: data => reply({ data }) });
      },
    };
    workers.push(worker);
    return worker;
  }, result => results.push(result), clock);
  const check = (text, live = true) => queue.check([{ name: "example.ts", text }], live);
  return { check, cancel: queue.cancel, fire, requests, results, workers, timers };
}

test("live diagnostics wait for a pause and submit only the latest draft to the incremental worker", () => {
  const f = checker();
  f.check("one");
  f.check("two");
  f.check("three");
  assert.equal(f.timers.size, 1);
  assert.equal(f.requests.length, 0);
  f.fire(600);
  assert.equal(f.requests[0].text, "three");
  f.check("four");
  f.fire(600);
  assert.equal(f.requests.length, 1, "only one worker request can be in flight");
  f.requests[0].finish({ issues: ["stale"] });
  assert.deepEqual(f.results, []);
  assert.equal(f.requests[1].text, "four");
  assert.equal(f.workers.length, 1);
  f.requests[1].finish({ issues: [] });
  assert.deepEqual(f.results, [{ issues: [] }]);
  f.fire(90_000);
  assert.ok(f.workers[0].stopped);
});

test("a failed check cannot report on an edit still waiting for its pause", () => {
  const f = checker();
  f.check("before", false);
  f.check("after");
  f.requests[0].finish({ error: "stale" });
  assert.equal(f.requests.length, 1);
  assert.deepEqual(f.results, []);
  f.fire(600);
  assert.ok(f.workers[0].stopped);
  assert.equal(f.requests[1].text, "after");
  f.requests[1].finish({ issues: [] });
  assert.deepEqual(f.results, [{ issues: [] }]);
});

test("cancelling discards timers and late replies, even when another check has started", () => {
  const f = checker();
  f.check("pending");
  f.cancel();
  assert.equal(f.timers.size, 0);
  assert.equal(f.workers.length, 0);
  f.check("old file", false);
  f.check("old edit");
  f.cancel();
  assert.ok(f.workers[0].stopped);
  assert.equal(f.timers.size, 0);
  f.check("new selection", false);
  f.requests[0].finish({ error: "late" });
  f.requests[1].finish({ issues: ["new result"] });
  assert.deepEqual(f.results, [{ issues: ["new result"] }]);
});

test("a timed-out check restarts the latest draft, while oversized edits stay out of the worker", () => {
  const f = checker();
  f.check("old", false);
  f.check("new");
  f.fire(600);
  f.fire(30_000);
  assert.ok(f.workers[0].stopped);
  assert.equal(f.requests[1].text, "new");
  f.requests[0].finish({ issues: ["late"] });
  assert.deepEqual(f.results, []);
  f.fire(30_000);
  assert.match(f.results[0].error, /30 seconds/);
  f.check("é".repeat(530_000));
  f.fire(600);
  assert.match(f.results[1].error, /1 MiB/);
  assert.equal(f.requests.length, 2);
});
