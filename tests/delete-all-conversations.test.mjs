import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const backend = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

test("delete-all requires two distinct confirmations before invoking the backend", () => {
  const firstDialog = app.slice(app.indexOf("{deleteAllStep === 1"), app.indexOf("{deleteAllStep === 2"));
  const finalDialog = app.slice(app.indexOf("{deleteAllStep === 2"), app.indexOf("{showRestartModal &&"));
  assert.match(firstDialog, /A second confirmation is required before anything is deleted/);
  assert.match(firstDialog, /\{deleteAllPlan && \(\s*<button[^>]+onClick=\{\(\) => setDeleteAllStep\(2\)\}/);
  assert.match(finalDialog, /Type <strong>DELETE<\/strong> to permanently delete/);
  assert.match(app, /deleteAllStep !== 2 \|\| deleteAllText\.trim\(\)\.toUpperCase\(\) !== "DELETE"/);
  assert.equal(app.match(/api\.removeAll\(operationId\)/g)?.length, 1);
  assert.match(finalDialog, /onClick=\{deleteAllConfirmed\}/);
});

test("both confirmations name the linked computers in the saved deletion plan", () => {
  assert.match(app, /await api\.prepareRemoveAll\(operationId\);\s*if \(deleteAllOperation\.current === operationId\) setDeleteAllPlan\(plan\);/);
  assert.match(app, /deleteAllPlan\.peers\.map\(\(peer\) => <li key=\{peer\.id\}>\{peer\.name\}<\/li>\)/);
  assert.equal(app.match(/\{deleteAllComputers\}/g)?.length, 2);
  assert.match(app, /Offline computers will receive the deletion request when they reconnect/);
});

test("incoming delete-all refreshes the sidebar and clears a deleted chat selection", () => {
  assert.match(app, /onConversationsCleared\(\(ids\) => \{\s*if \(disposed\) return;\s*setCurrent\(\(open\) => open && ids\.includes\(open\) \? null : open\);\s*void refreshAfterEvent\(\);/);
});

test("delete-all preparation and execution use dedicated registered commands", () => {
  assert.match(api, /prepareRemoveAll: \(operationId: string\) =>\s*invoke<[^>]+>\("prepare_delete_all_conversations", \{ operationId \}\)/);
  assert.match(api, /removeAll: \(operationId: string\) => invoke<number>\("delete_all_conversations", \{ operationId \}\)/);
  assert.match(backend, /\bfn prepare_delete_all_conversations\(/);
  assert.match(backend, /\bfn delete_all_conversations\(/);
  assert.match(backend, /^\s+prepare_delete_all_conversations,\r?$/m);
  assert.match(backend, /^\s+delete_all_conversations,\r?$/m);
});
