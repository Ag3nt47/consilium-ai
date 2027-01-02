import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { SOURCE_LIMIT } from "../scripts/source-outline.mjs";

const command = (name, args, input) => spawnSync(process.execPath,
  [fileURLToPath(new URL(`../scripts/${name}.mjs`, import.meta.url)), ...args], { input, encoding: "utf8" });
const original = "\uFEFFintro\r\n# Edit\r\nold\r\n# Keep\r\ncafé 🌱 \uFFFD\r\n";

function fixture(t) {
  const folder = mkdtempSync(join(tmpdir(), "consilium-symbol-bytes-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const file = join(folder, "guide.md");
  writeFileSync(file, original);
  const read = command("symbol-edit", [file, "Edit"]);
  assert.equal(read.status, 0, read.stderr);
  const mark = /mark ([0-9a-f]{12})/.exec(read.stdout)[1];
  const edit = (input, stdin = false) => {
    const source = stdin ? "-" : join(folder, "change.txt");
    if (!stdin) writeFileSync(source, input);
    return command("symbol-edit", [file, "Edit", "--mark", mark, "--with", source], stdin ? input : undefined);
  };
  const refuse = (input, reason, stdin) => {
    const before = readFileSync(file);
    const result = edit(input, stdin);
    assert.equal(result.status, 1, result.stderr);
    assert.match(result.stderr, reason);
    assert.equal(result.stdout, "");
    assert.deepEqual(readFileSync(file), before);
    assert.ok(!readdirSync(folder).some((item) => item.startsWith(".symbol-edit-")));
  };
  return { file, edit, refuse };
}

test("an invalid byte outside the selected section blocks the edit and the outline", (t) => {
  const { file, refuse } = fixture(t);
  // The chosen section is unchanged since the mark was printed.
  writeFileSync(file, Buffer.concat([Buffer.from(original), Buffer.of(0xff)]));
  refuse("# Edit\nnew", /UTF-8/);
  for (const result of [command("symbol-map", [file]), command("symbol-edit", [file, "Edit"])]) {
    assert.equal(result.status, 1);
    assert.match(result.stderr, /UTF-8/);
    assert.equal(result.stdout, "");
  }
});

for (const stdin of [false, true]) {
  const via = stdin ? "stdin" : "a file";
  test("refuse a truncated UTF-8 replacement from " + via, (t) => {
    fixture(t).refuse(Buffer.concat([Buffer.from("# Edit\nnew"), Buffer.of(0xe2, 0x82)]), /UTF-8/, stdin);
  });
  test("bound the raw replacement before trimming from " + via, (t) => {
    const prefix = "# Edit\nnew\n";
    fixture(t).refuse(prefix + "\n".repeat(SOURCE_LIMIT + 1 - prefix.length), /1 MiB/, stdin);
  });
  test("a valid edit from " + via + " preserves the BOM, CRLF, Unicode and literal U+FFFD", (t) => {
    const { file, edit } = fixture(t);
    const result = edit("# Edit\n東京\n\uFFFD", stdin);
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(readFileSync(file), Buffer.from(original.replace("old", "東京\r\n\uFFFD")));
  });
}

test("bound the final UTF-8 file in bytes after restoring CRLF", (t) => {
  const { file, edit, refuse } = fixture(t);
  const replacement = "# Edit\n🌱\n" + "x".repeat(SOURCE_LIMIT - Buffer.byteLength(original.replace("old", "🌱\r\n")));
  refuse(replacement + "x", /1 MiB/);
  const result = edit(replacement);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(readFileSync(file).length, SOURCE_LIMIT);
});
