import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import vm from "node:vm";

let typescript;
try {
  const imported = await import("typescript-ast");
  typescript = imported.default ?? imported;
} catch (cause) {
  const missing = cause?.code === "ERR_MODULE_NOT_FOUND" &&
    /Cannot find (?:package|module) 'typescript-ast'/.test(cause.message);
  if (!missing) throw cause;
}

// The privacy job intentionally runs without frontend dependencies.
const options = {
  skip: !typescript && "Runs in the frontend job with installed dependencies",
};
const source = await readFile(
  new URL("../src/transcription-ui.tsx", import.meta.url), "utf8",
);
const compiled = typescript?.transpileModule(source, {
  compilerOptions: {
    module: typescript.ModuleKind.CommonJS,
    target: typescript.ScriptTarget.ES2022,
    jsx: typescript.JsxEmit.ReactJSX,
  },
}).outputText;

const installed = {
  installed: true,
  downloading: false,
  downloaded_bytes: 1,
  total_bytes: 1,
  model: "test-model",
};
const missing = { ...installed, installed: false, downloaded_bytes: 0 };

function deferred() {
  let resolve, reject;
  const promise = new Promise((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

// Execute the actual hook with controlled React scheduling and IPC promises.
function fixture() {
  const slots = [];
  const effects = [];
  const statuses = [];
  const installations = [];
  const timers = new Map();
  let cursor = 0;
  let dirty = true;
  let state;
  let timerId = 0;

  const same = (a, b) => a && b &&
    a.length === b.length && a.every((value, i) => Object.is(value, b[i]));

  const react = {
    useState(initial) {
      const i = cursor++;
      if (!(i in slots)) {
        slots[i] = {
          value: typeof initial === "function" ? initial() : initial,
        };
      }
      return [slots[i].value, (update) => {
        const next = typeof update === "function"
          ? update(slots[i].value) : update;
        if (!Object.is(next, slots[i].value)) {
          slots[i].value = next;
          dirty = true;
        }
      }];
    },
    useRef(initial) {
      const i = cursor++;
      if (!(i in slots)) slots[i] = { current: initial };
      return slots[i];
    },
    useCallback(callback, deps) {
      const i = cursor++;
      if (!same(slots[i]?.deps, deps)) {
        slots[i] = { value: callback, deps };
      }
      return slots[i].value;
    },
    useEffect(effect, deps) {
      const i = cursor++;
      const previous = slots[i];
      if (same(previous?.deps, deps)) return;
      const slot = { deps, cleanup: previous?.cleanup };
      slots[i] = slot;
      effects.push(() => {
        slot.cleanup?.();
        slot.cleanup = effect();
      });
    },
  };

  const exported = {};
  vm.runInNewContext(compiled, {
    exports: exported,
    module: { exports: exported },
    Error,
    require(name) {
      if (name === "react") return react;
      if (name === "react/jsx-runtime") {
        return {
          jsx: (type, props) => ({ type, props }),
          jsxs: (type, props) => ({ type, props }),
        };
      }
      if (name === "./transcription") {
        return {
          getTranscriptionStatus() {
            const job = deferred();
            statuses.push(job);
            return job.promise;
          },
          installTranscriptionModel() {
            const job = deferred();
            installations.push(job);
            return job.promise;
          },
        };
      }
      throw new Error(`Unexpected hook import: ${name}`);
    },
    setTimeout(callback) {
      const id = ++timerId;
      timers.set(id, callback);
      return id;
    },
    clearTimeout(id) { timers.delete(id); },
  });

  function flush() {
    let iterations = 0;
    while (dirty || effects.length) {
      assert.ok(++iterations < 50, "Hook failed to settle");
      if (dirty) {
        dirty = false;
        cursor = 0;
        state = exported.useLocalDictation(true);
      }
      for (const effect of effects.splice(0)) effect();
    }
  }

  async function settle() {
    await new Promise(setImmediate);
    flush();
  }

  flush();
  return {
    get state() { return state; },
    statuses,
    installations,
    flush,
    settle,
    async resolveStatus(value) {
      assert.ok(statuses.length);
      statuses.at(-1).resolve(value);
      await settle();
    },
    poll() {
      const entry = timers.entries().next().value;
      assert.ok(entry, "Expected a scheduled status check");
      timers.delete(entry[0]);
      entry[1]();
    },
  };
}

for (const message of [
  "Microphone permission denied",
  "Microphone disconnected",
  "Transcription failed",
]) {
  test(`recorder recovery: ${message}`, options, async () => {
    const f = fixture();
    await f.resolveStatus(installed);
    assert.equal(f.state.ready, true);
    const fail = f.state.fail;

    f.state.fail(message);
    f.flush();
    assert.equal(f.state.error, message);
    assert.equal(f.state.ready, false);
    assert.equal(f.state.fail, fail, "Error callback must remain stable");

    f.state.retry();
    f.flush();
    assert.equal(f.state.status, null);
    assert.equal(f.state.ready, false);
    await f.resolveStatus(installed);
    assert.equal(f.state.error, null);
    assert.equal(f.state.ready, true);
  });
}

test("pending status cannot revive a failed recorder", options, async () => {
  const f = fixture();
  await f.resolveStatus({ ...installed, downloading: true });
  f.poll();

  f.state.fail("Microphone disconnected");
  f.flush();
  await f.resolveStatus(installed);

  assert.equal(f.state.error, "Microphone disconnected");
  assert.equal(f.state.ready, false);
});

test("retry ignores status replies from before retry", options, async () => {
  const f = fixture();
  const old = f.statuses[0];
  f.state.retry();
  f.flush();

  old.resolve(installed);
  await f.settle();
  assert.equal(f.state.status, null);
  assert.equal(f.state.ready, false);

  await f.resolveStatus(missing);
  assert.equal(f.state.status.installed, false);
});

test("download failure persists and redownload stays explicit", options, async () => {
  const f = fixture();
  await f.resolveStatus(missing);

  const first = f.state.install();
  f.flush();
  f.installations[0].reject(new Error("Download failed"));
  await first;
  f.flush();
  await f.resolveStatus(missing);

  assert.equal(f.state.error, "Download failed");
  assert.equal(f.state.ready, false);

  f.state.retry();
  f.flush();
  await f.resolveStatus(missing);
  assert.equal(f.state.error, null);
  assert.equal(f.state.ready, false);
  assert.equal(f.installations.length, 1, "Retry must not download automatically");

  const second = f.state.install();
  f.flush();
  f.installations[1].resolve(installed);
  await second;
  f.flush();
  await f.resolveStatus(installed);
  assert.equal(f.state.ready, true);
});

test("retry discovers an invalidated model before recording", options, async () => {
  const f = fixture();
  await f.resolveStatus(installed);
  f.state.fail("Model checksum mismatch");
  f.flush();

  f.state.retry();
  f.flush();
  assert.equal(f.state.ready, false);
  await f.resolveStatus(missing);

  assert.equal(f.state.status.installed, false);
  assert.equal(f.state.ready, false);
  assert.equal(f.state.error, null);
  assert.equal(f.installations.length, 0);
});

test("a failed status check can recover explicitly", options, async () => {
  const f = fixture();
  f.statuses[0].reject(new Error("Status unavailable"));
  await f.settle();
  assert.equal(f.state.error, "Status unavailable");
  assert.equal(f.state.ready, false);

  f.state.retry();
  f.flush();
  await f.resolveStatus(installed);
  assert.equal(f.state.ready, true);
});
