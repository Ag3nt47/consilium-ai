import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { IDLE_MS, readyToApply } from "../src/auto-ui-apply.mjs";
import { mayInterrupt } from "../src/may-interrupt.mjs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const workspace = readFileSync(new URL("../src/ProjectWorkspace.tsx", import.meta.url), "utf8");
const idle = { draft: "", attachments: 0, sending: false, unsavedEdits: 0, dialogOpen: false, editingOther: false, capturing: false };
const due = { ...idle, enabled: true, staged: true, updating: false, reading: false, idleMs: IDLE_MS };

test("the window may move only while the person holds nothing", () => {
  assert.equal(mayInterrupt(idle), true);
  assert.equal(mayInterrupt({ ...idle, draft: " \n " }), true, "blanks are nothing to lose");
  for (const held of [
    { draft: "half a thought" }, { attachments: 1 }, { sending: true }, { unsavedEdits: 1 },
    { dialogOpen: true }, { editingOther: true }, { capturing: true },
  ]) assert.equal(mayInterrupt({ ...idle, ...held }), false, JSON.stringify(held));
});

test("a screen update never reloads over an unsaved workspace edit or a message on its way", () => {
  assert.equal(readyToApply(due), true);
  assert.equal(readyToApply({ ...due, unsavedEdits: 1 }), false);
  assert.equal(readyToApply({ ...due, sending: true }), false);
  assert.equal(readyToApply({ ...due, draft: "kept across the reload" }), true);
  assert.match(app, /unsavedEdits: document\.querySelectorAll\(UNSAVED_EDIT\)\.length/);
  assert.match(workspace, /dirty \? "workspace-edit-dirty"/, "the mark that is counted is still drawn");
});

test("a reconnect asks the same rule before it opens another chat", () => {
  const focus = app.slice(app.indexOf("onReconnectFocus(async"), app.indexOf("onReconnectSync("));
  assert.ok(focus.indexOf("mayInterrupt(heldWork.current())") > 0);
  assert.ok(focus.indexOf("mayInterrupt(heldWork.current())") < focus.indexOf("setCurrent("));
});

test("delete removes the conversation its dialog was opened for, whichever is open by then", () => {
  assert.match(app, /setConfirmDelete\(\{ id: current, title: meta\.title \}\)/);
  const confirmed = app.slice(app.indexOf("async function deleteConfirmed"), app.indexOf("// Both confirmations show"));
  assert.match(confirmed, /const \{ id \} = confirmDelete;[\s\S]*api\.remove\(id\)/);
  assert.doesNotMatch(confirmed, /api\.remove\(current\)/);
});
