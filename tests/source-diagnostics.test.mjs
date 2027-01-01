import assert from "node:assert/strict";
import { test } from "node:test";
import { validateSelection } from "../scripts/source-diagnostics.mjs";

// The privacy job runs without node_modules. Language-service cases run in the
// front-end job after npm ci, alongside the other source preflight tests.
test("the offline selection is limited to distinct files from one folder", () => {
  for (const name of ["../index.ts", "C:\\out.ts", "tests/out.ts", "x.py", "notes.md"]) {
    assert.throws(() => validateSelection([{ name, size: 100 }]), /single folder/);
  }
  assert.throws(() => validateSelection([{ name: "a.ts", size: 1 }, { name: "A.ts", size: 1 }]), /different name/);
  assert.throws(() => validateSelection(Array(17).fill({ name: "file.ts", size: 1 })), /1 to 16/);
});
