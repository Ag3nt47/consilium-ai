import assert from "node:assert/strict";
import test from "node:test";
import { editorText, noteEdit } from "../src/features/core/project-note.mjs";

const note = { root: "chosen project", revision: "old revision", content: "Goals\r\nKeep offline.\r\n" };

test("notes retain their canonical root, base revision and line endings on save", () => {
  assert.equal(editorText(note.content), "Goals\nKeep offline.\n");
  assert.deepEqual(noteEdit(note, "Goals\nShip offline.\n"), {
    root: note.root, base: note.revision, content: "Goals\r\nShip offline.\r\n",
  });
  for (const ending of ["\r", "\n", "\r\n"]) {
    const existing = { ...note, content: "Now" + ending };
    assert.equal(noteEdit(existing, editorText(existing.content)).content, existing.content);
  }
  assert.equal(noteEdit({ ...note, content: "" }, "New\n").content, "New\n");
  assert.throws(() => noteEdit({ ...note, content: "a\r\nb\n" }, "x"), /Mixed line endings/);
});

test("the limit counts UTF-8 bytes and any restored line endings", () => {
  const large = "π".repeat(256 * 1024);
  assert.equal(noteEdit(note, large).content, large);
  assert.throws(() => noteEdit(note, large + "x"), /512 KiB/);
  assert.throws(() => noteEdit(note, "x".repeat(512 * 1024 - 1) + "\n"), /512 KiB/);
  assert.throws(() => noteEdit(note, "a\0b"), /plain text/);
});
