import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { sourceParser } from "./parse-source.mjs";
import { createOutlineSession, outlineSourceText, SOURCE_LIMIT } from "./source-outline.mjs";

test("outlines show binding identifiers and omit initializer and computed-name expressions", () => {
  const source = [
    'const { original: renamed = "OMIT_DEFAULT", nested: [first, , ...rest] } = obj;',
    'class Entry { [makeName("OMIT_EXPRESSION")]() {} ["fixed"]() {} }',
  ].join("\n");
  const { rows } = outlineSourceText(sourceParser(), "example.ts", source);
  assert.deepEqual(rows, [
    "1 binding renamed",
    "1 binding first",
    "1 binding rest",
    "2 class Entry",
    "2 member Entry.[computed]",
    '2 member Entry.["fixed"]',
  ]);
});

test("qualified TypeScript outlines include nested declarations and bound output", () => {
  const dir = mkdtempSync(join(tmpdir(), "consilium-symbol-map-"));
  try {
    const file = join(dir, "example.ts");
    writeFileSync(file, [
      "namespace Outer.Inner {",
      "  export class Entry { getValue() { return 1; } }",
      ...Array.from({ length: 105 }, (_, index) => `  export const value${index} = ${index};`),
      "}",
    ].join("\n"));
    const outline = (filter) => {
      const result = spawnSync(process.execPath, ["scripts/symbol-map.mjs", file, "--filter", filter], { encoding: "utf8" });
      assert.equal(result.status, 0, result.stderr);
      return result.stdout;
    };
    assert.match(outline("Outer.Inner.Entry"), /2 member Outer\.Inner\.Entry\.getValue/);
    const bounded = outline("Outer.Inner.value");
    assert.match(bounded, /100 rows/);
    assert.match(bounded, /5 additional rows omitted\./);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("outline filters and function scopes reuse one parsed source with unchanged output", async () => {
  const ts = sourceParser();
  let parses = 0;
  let reads = 0;
  const outline = createOutlineSession({ ...ts, createSourceFile(...args) {
    parses++;
    return ts.createSourceFile(...args);
  } });
  const text = "const first = 1;\nfunction task() { const inner = 2; function nested() {} }";
  const file = { name: "example.ts", size: text.length, text: async () => { reads++; return text; } };
  assert.deepEqual(await outline({ file }), outlineSourceText(ts, file.name, text));
  for (const options of [{ filter: "FIRST" }, { functionName: "task" }, { functionName: "task", filter: "inner" }]) {
    assert.deepEqual(await outline(options), outlineSourceText(ts, file.name, text, options.functionName, options.filter));
  }
  assert.equal(parses, 1);
  assert.equal(reads, 1);
});

test("a new file with identical metadata replaces the cached outline", async () => {
  const outline = createOutlineSession(sourceParser());
  const file = (text) => new File([text], "example.ts", { lastModified: 1 });
  const first = file("const first = 1;");
  const other = file("const other = 1;");
  assert.equal(first.size, other.size);
  assert.deepEqual((await outline({ file: first })).rows, ["1 binding first"]);
  assert.deepEqual((await outline({ file: other })).rows, ["1 binding other"]);
  assert.deepEqual((await outline({ filter: "first" })).rows, []);
});

test("invalid replacement files clear the old source and allow a clean retry", async () => {
  const badFiles = [
    { name: "example.txt", size: 10, text: async () => "const bad = 1;" },
    { name: "example.ts", size: SOURCE_LIMIT + 1, text: async () => { throw new Error("Must not read oversized source"); } },
    { name: "example.ts", size: 10, text: async () => { throw new Error("Read failed"); } },
    new File(["const broken = ;"], "example.ts"),
  ];
  for (const [index, file] of badFiles.entries()) {
    const outline = createOutlineSession(sourceParser());
    await outline({ file: new File(["const previous = 1;"], "example.ts") });
    await assert.rejects(outline({ file }), [
      /JavaScript or TypeScript/, /up to 1 MiB/, /Read failed/, /Parse error at/,
    ][index]);
    await assert.rejects(outline({}), /Choose a source file/);
    assert.deepEqual((await outline({ file: new File(["const next = 2;"], "example.ts") })).rows, ["1 binding next"]);
  }
});

test("cached outlines keep the row cap and can recover from an unknown function", async () => {
  const outline = createOutlineSession(sourceParser());
  const text = Array.from({ length: 105 }, (_, index) => `const value${index} = ${index};`).join("\n");
  const first = await outline({ file: new File([text], "example.ts") });
  assert.equal(first.rows.length, 100);
  assert.equal(first.omitted, 5);
  await assert.rejects(outline({ functionName: "missing" }), /Top-level function/);
  assert.deepEqual(await outline({ filter: "value" }), first);
});

test("successive edits reuse the syntax tree and match a fresh parse, including deletions and Unicode", async () => {
  const ts = sourceParser();
  let parses = 0, updates = 0;
  const outline = createOutlineSession({ ...ts,
    createSourceFile(...args) { parses++; return ts.createSourceFile(...args); },
    updateSourceFile(...args) { updates++; return ts.updateSourceFile(...args, true); },
  });
  const lines = [
    "const hello = '🌊';", "export function greet() { return hello; }",
    "class Greeting { label = greet(); }",
  ];
  const initial = lines.join("\n");
  const check = async (content, name = "sample.ts") => {
    const file = new File([content], name, { lastModified: 1 });
    assert.deepEqual(await outline({ file }), outlineSourceText(ts, name, content));
  };
  await check(initial);
  await check(initial);
  await check(initial.replace("🌊", "🌍"));
  await check(initial.replace("hello", "there").replace("label", "text"));
  await check("// prefix\r\n" + initial + "\nexport type Result = string;");
  await check(lines[1]);
  await check("");
  await check(initial);
  assert.equal(updates, 2);
  assert.equal(parses, 5);
  await check(initial, "other.tsx");
  assert.equal(parses, 6);
  await assert.rejects(check("const broken = ;", "other.tsx"), /Parse error/);
  await assert.rejects(outline({}), /Choose a source file/);
  await check(initial, "other.tsx");
  assert.equal(parses, 7);
});

test("a declaration preview preserves the original tree, BOM, Unicode and CRLF around a qualified member", async () => {
  const outline = createOutlineSession(sourceParser());
  const content = "\uFEFF// 🌊\r\nnamespace Outer {\r\n  export class Entry {\r\n    read() { return 1; }\r\n  }\r\n}\r\n";
  const file = new File([content], "example.ts");
  const first = await outline({ file });
  const select = { action: "select", name: "Outer.Entry.read" };
  const selected = await outline({ edit: select });
  assert.deepEqual([selected.original, selected.start, selected.end], ["read() { return 1; }", 4, 4]);
  const edit = { revision: selected.revision, action: "preview", fresh: "read() {\n      return 2;\n    }" };
  await assert.rejects(outline({ edit: { ...edit, action: "copy" } }), /Preview/);
  const expected = edit.fresh.replaceAll("\n", "\r\n");
  assert.deepEqual(await outline({ edit }), { replacement: expected });
  assert.deepEqual(await outline({ edit: { ...edit, action: "copy" } }), { copy: content.replace(selected.original, expected) });
  assert.deepEqual(await outline({}), first);
  assert.equal((await outline({ edit: select })).original, selected.original);
  await assert.rejects(outline({ edit }), /Select the declaration again/);
});

test("preview refuses invalid syntax, renamed declarations, ambiguous names, extra statements and oversized input", async () => {
  const outline = createOutlineSession(sourceParser());
  const text = "function dup() {} function dup() {} function job() { return 1; } const x = 1;";
  const original = await outline({ file: new File([text], "test.js") });
  await assert.rejects(outline({ edit: { action: "select", name: "dup" } }), /More than one/);
  const { revision } = await outline({ edit: { action: "select", name: "job" } });
  const preview = (fresh) => outline({ edit: { action: "preview", revision, fresh } });
  await assert.rejects(preview("function job( {"), /Parse error/);
  await assert.rejects(preview("function job(x: string) {}"), /Invalid JavaScript/);
  await assert.rejects(preview("function other() {}"), /exact declaration/);
  await assert.rejects(preview("function job(){} const extra = 1;"), /exactly/);
  await assert.rejects(preview("function job(){} run();"), /exactly/);
  await assert.rejects(preview("function job(){ function nested() {} }"), /exactly/);
  await assert.rejects(preview("function job() {} // hide rest"), /exactly/);
  await assert.rejects(preview("function job() {" + " ".repeat(65536) + "}"), /64 KiB/);
  assert.deepEqual(await preview("function job() { return 2; }"), { replacement: "function job() { return 2; }" });
  await assert.rejects(outline({ edit: { action: "copy", revision, fresh: "unreviewed" } }), /Preview/);
  assert.deepEqual(await outline({}), original);
});

test("a changed file, stale selection or failed reread prevents preview and clipboard export", async () => {
  const outline = createOutlineSession(sourceParser());
  let text = "const x = 1; const y = 2;", unreadable = false;
  const file = { name: "example.ts", size: text.length, text: async () => {
    if (unreadable) throw new Error("file access lost");
    return text;
  } };
  const select = async () => {
    await outline({ file });
    const { revision } = await outline({ edit: { action: "select", name: "x" } });
    return { action: "preview", revision, fresh: "x = 9" };
  };
  const old = await select();
  text = text.replace("y = 2", "y = 3");
  await assert.rejects(outline({ edit: old }), /changed or became unreadable/);
  const next = await select();
  await assert.rejects(outline({ edit: old }), /Select the declaration again/);
  await assert.rejects(outline({ edit: { ...next, fresh: "x = 1, another = 2" } }), /exactly/);
  await outline({ edit: next });
  unreadable = true;
  await assert.rejects(outline({ edit: { ...next, action: "copy" } }), /changed or became unreadable/);
});

test("text files, filters and invalid input leave the compiler unloaded; script edits reuse it", async () => {
  let loads = 0;
  const outline = createOutlineSession(async () => { loads++; return sourceParser(); });
  const file = new File(["def greet():\n    return 1"], "demo.py");
  assert.match((await outline({ file })).rows.join(" "), /greet/);
  assert.deepEqual((await outline({ filter: "unknown" })).rows, []);
  await assert.rejects(outline({ file: new File(["oops"], "demo.invalid") }));
  await assert.rejects(outline({ file: { name: "big.js", size: SOURCE_LIMIT + 1 } }));
  assert.equal(loads, 0);
  for (const name of ["first", "second"]) {
    const script = new File(["function " + name + "() {}"], "demo.ts");
    assert.deepEqual((await outline({ file: script })).rows, ["1 function " + name]);
  }
  assert.equal(loads, 1);
  await outline({ file });
  await assert.rejects(outline({ edit: { action: "select", name: "second" } }), /outline first/);
});

test("failed compiler loading leaves no stale file and the next script can retry", async () => {
  let tries = 0;
  const outline = createOutlineSession(async () => {
    if (!tries++) throw new Error("missing module");
    return sourceParser();
  });
  const file = new File(["const fresh = 1;"], "draft.js");
  await assert.rejects(outline({ file }), /missing module/);
  await assert.rejects(outline({ filter: "fresh" }), /Choose a source file/);
  assert.deepEqual((await outline({ file })).rows, ["1 binding fresh"]);
});

test("downloads return only a reviewed whole file and use a separate inert name", async () => {
  const outline = createOutlineSession(sourceParser());
  const source = "\uFEFF// 🌱\r\nconst x = 1;\r\n// unchanged\r\n";
  const file = new File([source], "../dir\\CON\u202E.exe.JS");
  await outline({ file });
  const { revision } = await outline({ edit: { action: "select", name: "x" } });
  const edit = { action: "download", fresh: "x = 2", revision };
  await assert.rejects(outline({ edit }), /Preview/);
  await outline({ edit: { ...edit, action: "preview" } });
  await assert.rejects(outline({ edit: { ...edit, fresh: "x = 3" } }), /Preview/);
  await assert.rejects(outline({ edit: { ...edit, revision: 0 } }), /Select the declaration/);
  assert.deepEqual(await outline({ edit }), {
    download: source.replace("x = 1", "x = 2"), filename: "edited-CON-exe.js.txt",
  });
  assert.deepEqual(Buffer.from(await file.arrayBuffer()), Buffer.from(source));
  const invalid = { ...edit, fresh: 'x = "\ud800"' };
  await outline({ edit: { ...invalid, action: "preview" } });
  await assert.rejects(outline({ edit: invalid }), /UTF-8/);
  await outline({ file });
  await assert.rejects(outline({ edit }), /Select the declaration/);
});

test("downloads reread all source bytes after preview and reject external changes or lost access", async () => {
  for (const fault of ["changed", "unreadable", "invalid"]) {
    const outline = createOutlineSession(sourceParser());
    const text = "const x = 1; const y = 2;";
    let stale = false;
    const file = { name: "test.ts", size: text.length, arrayBuffer: async () => {
      if (stale && fault === "unreadable") throw Error("access lost");
      if (stale && fault === "invalid") return Uint8Array.of(0xff).buffer;
      return new TextEncoder().encode(stale ? text.replace("y = 2", "y = 3") : text).buffer;
    } };
    await outline({ file });
    const { revision } = await outline({ edit: { action: "select", name: "x" } });
    const edit = { action: "download", revision, fresh: "x = 4" };
    await outline({ edit: { ...edit, action: "preview" } });
    stale = true;
    await assert.rejects(outline({ edit }), /changed or became unreadable/);
    stale = false;
    await assert.rejects(outline({ edit }), /Select the declaration/);
  }
});
