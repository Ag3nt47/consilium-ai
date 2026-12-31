import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { wrapTo } from "../src/modal-focus.mjs";

test("Tab turns round at the ends of a dialog and is left alone between them", () => {
  assert.equal(wrapTo(2, 3, false, true), 0);
  assert.equal(wrapTo(0, 3, true, true), 2);
  assert.equal(wrapTo(1, 3, false, true), -1);
  assert.equal(wrapTo(1, 3, true, true), -1);
});

test("a focus outside the dialog, or on the dialog itself, is brought to a control in it", () => {
  assert.equal(wrapTo(-1, 3, false, false), 0);
  assert.equal(wrapTo(-1, 3, true, false), 2);
  assert.equal(wrapTo(-1, 3, false, true), -1, "the browser goes on to the next control by itself");
  assert.equal(wrapTo(-1, 3, true, true), 2, "backwards from the dialog itself would leave it");
  assert.equal(wrapTo(-1, 0, false, true), -1);
});

test("the whole page uses it, after a dialog's own keys", () => {
  assert.match(readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8"), /document\.addEventListener\("keydown", keepTabInDialog\)/);
});
