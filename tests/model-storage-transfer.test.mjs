import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

test("an Ollama download survives hiding, fails visibly, and only shows installed after verified retry", async t => {
  let ts;
  try { ts = (await import("typescript-ast")).default; }
  catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
    return t.skip("UI checks run with frontend dependencies installed");
  }
  const code = ts.transpileModule(readFileSync(new URL("../src/ModelStorage.tsx", import.meta.url), "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const slots = [], calls = [], exports = {};
  const item = { name: "Example", model: "demo:latest", bytes: 100, folder: "archive" };
  const alias = "registry.ollama.ai/library/Demo";
  let cursor, refreshes = 0;
  const jsx = (type, props) => ({ type, ...props });
  const react = {
    useEffect() {}, useCallback: fn => fn,
    useRef(initial) { return slots[cursor++] ??= { current: initial }; },
    useState(initial) {
      const i = cursor++;
      if (!(i in slots)) slots[i] = typeof initial === "function" ? initial() : initial;
      return [slots[i], value => { slots[i] = typeof value === "function" ? value(slots[i]) : value; }];
    },
  };
  const api = {
    archivedModels: async () => [],
    redownloadModel: model => new Promise((resolve, reject) => calls.push({ model, resolve, reject })),
  };
  const modules = { react, "./api": { api }, "./TransferMark": { TransferMark: "mark" }, "react/jsx-runtime": { jsx, jsxs: jsx } };
  vm.runInNewContext(code, { exports, require: name => modules[name] });
  function render() {
    cursor = 0;
    const storage = exports.useModelStorage(async () => { refreshes++; });
    const dialog = storage.dialog && storage.dialog.type(storage.dialog);
    const list = exports.ArchivedLocals({ items: [item], recover: storage.recover, transferFor: storage.transferFor });
    const nodes = [];
    function visit(node) {
      if (Array.isArray(node)) return node.forEach(visit);
      if (!node || typeof node !== "object") return;
      nodes.push(node);
      visit(node.children);
    }
    visit([list, dialog]);
    return { ...storage, mark: nodes.find(n => n.type === "mark"), heading: nodes.find(n => n.type === "h2"),
      primary: nodes.find(n => n.className === "btn primary"), close: nodes.find(n => n.className === "btn ghost"),
      error: nodes.find(n => n.role === "alert") };
  }
  render().recover(item, "Redownload");
  const before = render();
  assert.equal(before.mark.state, undefined);
  assert.equal(calls.length, 0);
  before.primary.onClick();
  before.primary.onClick();
  assert.deepEqual(calls.map(c => c.model), [item.model]);
  const active = render();
  assert.equal(active.mark.state, "downloading");
  assert.equal(active.heading.children.at(-1).state, "downloading");
  assert.equal(active.transferFor(alias), "downloading");
  assert.equal(active.transferFor("demo:7b"), undefined);
  assert.equal(active.primary.disabled, true);
  assert.equal(active.close.children, "Hide");
  active.close.onClick();
  render().recover(item, "Restore");
  assert.equal(render().dialog, null);
  calls[0].reject("Ollama disconnected");
  await new Promise(setImmediate);
  assert.equal(render().mark.state, "failed");
  assert.equal(refreshes, 0);
  render().recover(item, "Redownload");
  assert.equal(render().error.children, "Ollama disconnected");
  render().primary.onClick();
  assert.equal(render().error, undefined);
  assert.equal(render().mark.state, "downloading");
  render().close.onClick();
  calls[1].resolve("Verified locally");
  await new Promise(setImmediate);
  assert.equal(render().dialog, null);
  assert.equal(render().transferFor(alias), "installed");
  assert.equal(refreshes, 1);
});
