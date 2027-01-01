import { validateSelection } from "../scripts/source-diagnostics.mjs";

const PAUSE_MS = 600;
const DEADLINE_MS = 30_000;
const CACHE_IDLE_MS = 90_000;

// Keep the incremental parser warm. At most one check runs and only the latest
// replacement waits, even when a large selection is slower than the typist.
export function createDiagnosticQueue(makeWorker, publish, clock = globalThis) {
  let worker, timer, delay, active, pending;
  function release() {
    clock.clearTimeout(timer);
    worker?.terminate();
    worker = undefined;
  }

  function start() {
    if (active || !pending?.ready) return;
    const drafts = pending.drafts;
    pending = undefined;
    clock.clearTimeout(timer);
    active = finish;
    function finish(result) {
      if (active !== finish) return; // Cancelled, timed out or replaced.
      active = undefined;
      clock.clearTimeout(timer);
      if ("error" in result) release();
      else {
        worker.onmessage = worker.onerror = worker.onmessageerror = null;
        timer = clock.setTimeout(release, CACHE_IDLE_MS);
      }
      if (pending) start();
      else publish(result);
    }

    try {
      // Check pasted edits before copying data across the worker boundary.
      validateSelection(drafts.map(({ name, text }) => ({ name, size: new Blob([text]).size })));
    } catch (error) {
      finish({ error: error.message });
      return;
    }
    try {
      worker ??= makeWorker();
      worker.onmessage = event => finish(event.data);
      worker.onerror = worker.onmessageerror = () => finish({ error: "The local checker stopped. Try fewer files." });
      timer = clock.setTimeout(() => finish({ error: "The check took over 30 seconds. Try fewer files." }), DEADLINE_MS);
      worker.postMessage({ drafts });
    } catch {
      finish({ error: "Could not start the local checker." });
    }
  }

  function check(drafts, debounce = false) {
    clock.clearTimeout(delay);
    pending = { drafts, ready: !debounce };
    if (!debounce) return start();
    delay = clock.setTimeout(() => {
      pending.ready = true;
      start();
    }, PAUSE_MS);
  }

  function cancel() {
    clock.clearTimeout(delay);
    active = pending = undefined;
    release();
  }

  return { check, cancel };
}
