import assert from "node:assert/strict";
import { test } from "node:test";

// The compiler chunk imports shared helpers from the worker entry. WebKitGTK
// can evaluate that entry a second time in the same worker global. Import it
// with a distinct URL to reproduce that lifecycle even on Node and Chromium.
function worker(t) {
  const original = globalThis.self;
  t.after(() => {
    if (original === undefined) delete globalThis.self;
    else globalThis.self = original;
  });
  const replies = [];
  globalThis.self = { postMessage: reply => replies.push(reply) };
  return async data => {
    await self.onmessage({ data });
    assert.equal(replies.length, 1);
    const result = replies.pop();
    assert.equal(result.error, undefined);
    return result;
  };
}

test("loading worker helpers again preserves the file for subsequent filters", async t => {
  const ask = worker(t);
  await import("../src/source-outline.worker.ts?initial");
  const file = new File(["def alpha():\n    pass\ndef beta():\n    pass\n"], "example.py");
  assert.equal((await ask({ file })).rows.length, 2);
  await import("../src/source-outline.worker.ts?helpers");
  const result = await ask({ filter: "beta" });
  assert.deepEqual(result.rows, ["3-4 function beta"]);
});

test("the same worker can select, preview and export a declaration after loading compiler helpers", async t => {
  try { import.meta.resolve("typescript-ast"); }
  catch (error) {
    if (error.code !== "ERR_MODULE_NOT_FOUND") throw error;
    return t.skip("The compiler is available after npm ci.");
  }
  const ask = worker(t);
  await import("../src/source-outline.worker.ts?typescript");
  const source = 'class Widget {\n  draw() { return "jade"; }\n  clear() { return 0; }\n}\n';
  const file = new File([source], "widget.ts");
  assert.equal((await ask({ file })).rows.length, 3);
  await import("../src/source-outline.worker.ts?compiler-helpers");
  const selected = await ask({ edit: { action: "select", name: "Widget.draw" } });
  assert.equal(selected.original, 'draw() { return "jade"; }');
  const edit = { revision: selected.revision, fresh: 'draw() { return "onyx"; }' };
  assert.equal((await ask({ edit: { ...edit, action: "preview" } })).replacement, edit.fresh);
  const expected = source.replace("jade", "onyx");
  assert.deepEqual(await ask({ edit: { ...edit, action: "download" } }),
    { filename: "edited-widget.ts.txt", download: expected });
  assert.deepEqual(await ask({ edit: { ...edit, action: "copy" } }), { copy: expected });
  assert.equal(await file.text(), source);
});
