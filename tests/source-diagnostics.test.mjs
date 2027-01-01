import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import ts from "typescript-ast";
import { formatDiagnostic, sourceDiagnostics, validateSelection } from "../scripts/source-diagnostics.mjs";

const dir = new URL("../node_modules/typescript-ast/lib/", import.meta.url);
const libs = Object.fromEntries(readdirSync(dir).filter(name => /^lib\..*\.d\.ts$/.test(name))
  .map(name => [name, readFileSync(new URL(name, dir), "utf8")]));
const check = files => sourceDiagnostics(ts, files, libs);

test("syntax errors point to the draft location and disappear after correction", () => {
  const text = "// source\nconst size = ;";
  const { issues: [issue], omitted } = check([{ name: "size.js", text }]);
  assert.equal(omitted, 0);
  assert.equal(issue.kind, "syntax");
  assert.equal(issue.start, text.indexOf(";"));
  assert.match(formatDiagnostic(issue), /^size.js:2:14 · TS1109/);
  assert.deepEqual(check([{ name: "size.js", text: "const size = 7;" }]), { issues: [], omitted: 0 });
});

test("language service checks sibling imports and browser globals without executing the user's code", () => {
  const files = [
    { name: "math.ts", text: "export function plus(x: number) { return x + 1; }" },
    { name: "view.tsx", text: 'import {plus} from "./math";\nthrow new Error("must never execute");\ndocument.title = String(plus("x"));' },
  ];
  const result = check(files);
  assert.equal(result.issues.length, 1);
  assert.equal(result.issues[0].index, 1);
  assert.equal(result.issues[0].code, 2345);
  files[1].text = files[1].text.replace('"x"', "7");
  assert.equal(check(files).issues.length, 0);
  assert.equal(check(files.slice(1)).issues[0].code, 2307);
});

test("diagnostic text, count and virtual project file scope are bounded", () => {
  const text = Array.from({ length: 45 }, (_, index) => "const value" + index + ": number = false;").join("\n");
  const result = check([{ name: "large.ts", text }]);
  assert.equal(result.issues.length, 40);
  assert.equal(result.omitted, 5);
  assert.ok(result.issues.every(row => row.message.length <= 300));
  for (const name of ["../index.ts", "C:\\out.ts", "tests/out.ts", "x.py", "notes.md"]) {
    assert.throws(() => validateSelection([{ name, size: 100 }]), /single folder/);
  }
  assert.throws(() => validateSelection([{ name: "a.ts", size: 1 }, { name: "A.ts", size: 1 }]), /different name/);
  assert.throws(() => validateSelection(Array(17).fill({ name: "file.ts", size: 1 })), /1 to 16/);
  assert.throws(() => check([{ name: "a.js", text: "é".repeat(530000) }]), /1 MiB/);
});
