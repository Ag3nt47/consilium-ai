import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import ts from "typescript-ast";
import { createDiagnosticSession, formatDiagnostic, sourceDiagnostics } from "./source-diagnostics.mjs";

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
  assert.throws(() => check([{ name: "a.js", text: "é".repeat(530000) }]), /1 MiB/);
});

test("same-size edits reuse unchanged ASTs and refresh diagnostics in unchanged importers", () => {
  let service;
  let builds = 0;
  let disposals = 0;
  const parser = { ...ts, createLanguageService(host) {
    builds++;
    service = ts.createLanguageService(host);
    const release = service.dispose;
    service.dispose = () => { disposals++; release(); };
    return service;
  } };
  const session = createDiagnosticSession(parser, libs);
  const files = [
    { name: "model.ts", lastModified: 1, text: "export const fixed = 3;\nexport const note = '😀';\nexport const count = 123;" },
    { name: "view.ts", lastModified: 1, text: 'import {count} from "./model";\nconst n: number = count;' },
  ];
  const tree = name => service.getProgram().getSourceFile("/workspace/" + name);
  assert.deepEqual(session.check(files).issues, []);
  const importer = tree("view.ts");
  const model = tree("model.ts");
  const untouched = model.statements[0];
  assert.deepEqual(session.check(files).issues, []);
  assert.equal(tree("model.ts"), model);
  files[0].text = files[0].text.replace("123", '"x"');
  assert.equal(files[0].text.length, model.text.length);
  const changed = session.check(files);
  assert.deepEqual(changed.issues.map(issue => [issue.name, issue.code]), [["view.ts", 2322]]);
  assert.equal(tree("view.ts"), importer);
  assert.notEqual(tree("model.ts"), model);
  assert.equal(tree("model.ts").statements[0], untouched);
  files[0].text = files[0].text.replace('"x"', "42");
  assert.deepEqual(session.check(files).issues, []);
  files[0].text = files[0].text.replace("42", "42 + 1");
  assert.deepEqual(session.check(files).issues, []);
  assert.equal(builds, 1);
  assert.equal(disposals, 0);
  session.dispose();
  session.dispose();
  assert.equal(disposals, 1);
});

test("replacing the selection or failing validation discards stale imports", () => {
  const session = createDiagnosticSession(ts, libs);
  const consumer = { name: "view.ts", text: 'import {id} from "./model"; const n: number = id;' };
  const model = { name: "model.ts", text: "export const id = 1;" };
  try {
    assert.equal(session.check([consumer]).issues[0].code, 2307);
    assert.deepEqual(session.check([consumer, model]).issues, []);
    assert.equal(session.check([consumer]).issues[0].code, 2307);
    assert.throws(() => session.check([model, model]), /different name/);
    assert.deepEqual(session.check([model, consumer]).issues, []);
  } finally {
    session.dispose();
  }
});
