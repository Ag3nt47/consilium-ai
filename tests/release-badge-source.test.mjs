import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";
import * as releaseBuild from "../src/release-build.mjs";

test("the release badge contacts only the selected source and discards stale responses and links", async t => {
  let ts;
  try { ts = (await import("typescript-ast")).default; }
  catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
    return t.skip("UI checks run with frontend dependencies installed");
  }
  const code = ts.transpileModule(readFileSync(new URL("../src/ReleaseBuildBadge.tsx", import.meta.url), "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const requests = [], links = [], effects = [], state = [], exports = {}, removed = [];
  let repository = null, cursor = 0, completed = 0, poll, checks = 0;
  let verify = async () => repository;
  const jsx = (type, props, key) => ({ type, props, key });
  const modules = {
    react: {
      useEffect(effect) { effects.push(effect); },
      useRef(initial) { return state[cursor++] ??= { current: initial }; },
      useState(initial) {
        const i = cursor++;
        if (!(i in state)) state[i] = typeof initial === "function" ? initial() : initial;
        return [state[i], value => { state[i] = value; }];
      },
    },
    "react/jsx-runtime": { jsx, jsxs: jsx },
    "./api": { api: { getUpdateRepository: () => { checks++; return verify(); } } },
    "./updates": { getUpdateRepository: () => repository, expectedRelease: () => null },
    "./release-build.mjs": releaseBuild,
    "./live-progress.mjs": { liveProgress: { finish: () => completed++, remove: id => removed.push(id) } },
    "@tauri-apps/plugin-opener": { openUrl: async url => links.push(url) },
  };
  vm.runInNewContext(code, {
    exports, require: name => modules[name], AbortController, setTimeout, clearTimeout,
    window: { setTimeout(fn) { poll = fn; }, clearTimeout() {} },
    document: { visibilityState: "visible", addEventListener() {}, removeEventListener() {} },
    fetch: (url, options) => new Promise(resolve => requests.push({
      url, options, reply: body => resolve({ ok: true, json: async () => body }),
    })),
  });
  const badge = () => exports.ReleaseBuildBadge({ repository, onFinished: () => completed++ });
  assert.equal(badge(), null);
  assert.equal(exports.ReleaseBuildBadge({ repository: "other/project" }), null);
  assert.equal(requests.length, 0);
  assert.equal(checks, 0);
  repository = "Alice/My-App";
  const component = badge();
  assert.equal(component.key, repository);
  component.type(component.props);
  const cleanup = effects[0]();
  t.after(cleanup);
  await new Promise(setImmediate);
  assert.equal(checks, 1);
  const api = "https://api.github.com/repos/Alice/My-App/actions";
  assert.equal(requests[0].url, api + "/workflows/release.yml/runs?branch=main&per_page=20");
  const run = { event: "push", status: "in_progress", id: 15 };
  requests[0].reply({ workflow_runs: [run] });
  await new Promise(setImmediate);
  assert.equal(requests[1].url, api + "/runs/15/jobs?per_page=30");
  for (const { options } of requests) {
    assert.equal(options.redirect, "error");
    assert.equal(options.credentials, "omit");
    assert.equal(options.referrerPolicy, "no-referrer");
  }
  requests[1].reply({ jobs: [] });
  await new Promise(setImmediate);
  cursor = 0;
  const button = component.type(component.props);
  await button.props.onClick();
  assert.deepEqual(links, ["https://github.com/Alice/My-App/actions/runs/15"]);
  // gh changed accounts while the app's persisted slug stayed the same.
  verify = async () => "Bob/My-App";
  poll();
  await new Promise(setImmediate);
  cursor = 0;
  assert.equal(component.type(component.props), null);
  assert.deepEqual(removed, ["release-build"]);
  await button.props.onClick();
  assert.equal(links.length, 1);
  verify = async () => { throw new Error("signed out"); };
  poll();
  await new Promise(setImmediate);
  assert.equal(requests.length, 2);
  assert.equal(checks, 4);
  verify = async () => repository;
  poll();
  await new Promise(setImmediate);
  repository = "Bob/My-App";
  assert.notEqual(badge().key, component.key);
  cleanup();
  assert.equal(requests[2].options.signal.aborted, true);
  requests[2].reply({ workflow_runs: [{ ...run, status: "completed", conclusion: "success" }] });
  await new Promise(setImmediate);
  await button.props.onClick();
  poll();
  assert.equal(completed, 0);
  assert.equal(links.length, 1);
  assert.equal(requests.length, 3);
  // A new mount begins verification and unmounts before the native response arrives.
  let resolve;
  verify = () => new Promise(done => { resolve = done; });
  cursor = 0;
  state.length = effects.length = 0;
  const next = badge();
  next.type(next.props);
  const stop = effects[0]();
  repository = null;
  stop();
  resolve("Bob/My-App");
  await new Promise(setImmediate);
  assert.equal(requests.length, 3);
});
