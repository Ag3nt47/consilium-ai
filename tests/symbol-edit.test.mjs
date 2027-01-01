import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { createRequire } from "node:module";

// The privacy job intentionally runs without npm ci; the frontend job runs these with the pinned parser.
let parserAvailable;
try { createRequire(import.meta.url).resolve("typescript-ast"); parserAvailable = true; }
catch (error) { if (error.code !== "MODULE_NOT_FOUND") throw error; parserAvailable = false; }
const needsParser = parserAvailable ? {} : { skip: "Install the pinned source parser with npm ci (required in frontend CI)." };

const editor = fileURLToPath(new URL("../scripts/symbol-edit.mjs", import.meta.url));
const map = fileURLToPath(new URL("../scripts/symbol-map.mjs", import.meta.url));
const run = (script, args, input) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8", input });
function fixture(text, ext, fn) {
  const dir = mkdtempSync(join(tmpdir(), "symbol-edit-boundary-"));
  const file = join(dir, "source." + ext);
  try {
    writeFileSync(file, text);
    const read = (name) => {
      const result = run(editor, [file, name]);
      assert.equal(result.status, 0, result.stderr);
      const mark = /mark ([0-9a-f]{12})/.exec(result.stdout)?.[1];
      assert.ok(mark, result.stdout);
      return mark;
    };
    const edit = (name, mark, replacement) => run(editor, [file, name, "--mark", mark, "--with", "-"], replacement);
    const unchanged = () => {
      assert.deepEqual(readFileSync(file), Buffer.from(text));
      assert.deepEqual(readdirSync(dir), ["source." + ext]);
    };
    fn({ file, read, edit, unchanged });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

for (const [label, ext, text, name, replacement] of [
  ["an extra executable statement", "js", "function task() {}\nfunction keep() {}\n", "task", "function task() {}\nrun()"],
  ["a second variable", "ts", "const task = 1;\nconst keep = 2;\n", "task", "task = 3, extra = 9"],
  ["a second class member", "ts", "class K { task() {} keep() {} }\n", "K.task", "task() {} extra() {}"],
  ["a commented-out sibling", "ts", "function task() {} function keep() {}\n", "task", "function task() {} //"],
  ["a different declaration kind", "ts", "function task() {}\nfunction keep() {}\n", "task", "class task {}"],
]) {
  test("the CLI refuses " + label + " and leaves the file byte-identical", needsParser, () => {
    fixture(text, ext, ({ read, edit, unchanged }) => {
      const result = edit(name, read(name), replacement);
      assert.equal(result.status, 1, result.stdout);
      assert.match(result.stderr, /exactly the selected declaration/);
      unchanged();
    });
  });
}

test("a qualified CRLF declaration edit is byte-exact, repeatable and rejects stale marks", needsParser, () => {
  const text = "\uFEFF// 🌱\r\nnamespace Outer {\r\n  export class K {\r\n    task() { return 1; }\r\n    keep() {}\r\n  }\r\n}\r\n";
  fixture(text, "ts", ({ file, read, edit, unchanged }) => {
    const first = run(map, [file, "--filter", "Outer.K"]);
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /4 member Outer\.K\.task/);
    assert.deepEqual(run(map, [file, "--filter", "Outer.K"]).stdout, first.stdout);
    const mark = read("Outer.K.task");
    assert.equal(edit("Outer.K.task", mark, "task( {").status, 1);
    unchanged();
    const fresh = "    task() {\n      return 2;\n    }\n";
    const result = edit("Outer.K.task", mark, fresh);
    assert.equal(result.status, 0, result.stderr);
    const expected = text.replace("task() { return 1; }", "task() {\r\n      return 2;\r\n    }");
    assert.deepEqual(readFileSync(file), Buffer.from(expected));
    const after = run(map, [file, "--filter", "Outer.K"]);
    assert.equal(after.status, 0, after.stderr);
    assert.match(after.stdout, /4-6 member Outer\.K\.task/);
    assert.match(after.stdout, /7 member Outer\.K\.keep/);
    assert.equal(run(map, [file, "--filter", "Outer.K"]).stdout, after.stdout);
    const stale = edit("Outer.K.task", mark, "task() { return 3; }");
    assert.equal(stale.status, 1);
    assert.match(stale.stderr, /not as it was when it was read/);
    assert.deepEqual(readFileSync(file), Buffer.from(expected));
  });
});
