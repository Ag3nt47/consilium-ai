import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const cli = fileURLToPath(new URL("./language-feedback.mjs", import.meta.url));
function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-feedback-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  return {
    cwd,
    write: (file, text) => writeFileSync(join(cwd, file), text),
    run: (...args) => spawnSync(process.execPath, [cli, "--json", ...args], { cwd, encoding: "utf8", timeout: 65_000 }),
  };
}

test("the language service checks selected imports, separates hints and never runs the project", (t) => {
  const { cwd, write, run } = fixture(t);
  write("tsconfig.json", JSON.stringify({ compilerOptions: { plugins: [{ name: "./plugin.js" }], noCheck: true } }));
  write("plugin.js", 'require("fs").writeFileSync("ran", "yes")');
  write("values.ts", "export const value = 42;\n");
  write("unselected.ts", "export const other = true;\n");
  write("check.ts", [
    'import { value } from "./values";',
    'import { other } from "./unselected";',
    'const unused = true;',
    'export const bad: string = value;',
    'export const ok: Promise<string[]> = Promise.resolve(["ok"]);',
    'throw new Error("Must never run");',
  ].join("\n"));
  write("broken.js", "export const broken = ;\n");
  write("types.d.ts", "export type Missing = UndefinedType;\n");
  write("many.ts", Array.from({ length: 35 }, (_, n) => `export const e${n}: number = "wrong";`).join("\n"));

  const answer = run("check.ts", "values.ts", "broken.js", "types.d.ts", "many.ts", "values.ts");
  assert.equal(answer.status, 1, answer.stderr || answer.error?.message);
  const { ok, checked, errors, hints, omitted } = JSON.parse(answer.stdout);
  assert.equal(ok, false);
  assert.equal(checked, 5);
  assert.ok(errors.some((item) => item.kind === "semantic" && item.line === 4 && item.column === 14 && item.code === 2322));
  assert.ok(errors.some((item) => item.kind === "syntax" && item.path === "broken.js"));
  assert.ok(errors.some((item) => item.kind === "semantic" && item.path === "types.d.ts" && item.code === 2304));
  assert.ok(errors.some((item) => item.code === 2307 && item.line === 2));
  assert.ok(!errors.some((item) => item.path === "check.ts" && [1, 5].includes(item.line)));
  assert.equal(errors.length, 24);
  assert.ok(omitted.errors > 0);
  assert.ok(hints.some((item) => item.kind === "suggestion" && item.code === 6133));
  assert.equal(existsSync(join(cwd, "ran")), false);
  assert.equal(existsSync(join(cwd, "check.js")), false);
});

test("IDE suggestions alone pass", (t) => {
  const { write, run } = fixture(t);
  write("sample.ts", "const unused = true; export {};\n");
  const answer = run("sample.ts");
  assert.equal(answer.status, 0, answer.stderr || answer.stdout);
  const report = JSON.parse(answer.stdout);
  assert.ok(report.ok && !report.errors.length && report.hints.some((hint) => hint.code === 6133));
});

test("invalid names and oversized selections fail before analysis", (t) => {
  const { cwd, write, run } = fixture(t);
  write("large.ts", " ".repeat(1024 * 1024 + 1));
  for (const name of ["a.ts", "b.ts", "c.ts"]) write(name, " ".repeat(750_000));
  for (const args of [[], ["../outside.ts"], ["notes.txt"], ["large.ts"], ["a.ts", "b.ts", "c.ts"], Array(17).fill("a.ts")]) {
    const answer = run(...args);
    assert.equal(answer.status, 2, answer.stderr);
    assert.equal(answer.stdout, "");
  }
  if (process.platform !== "win32") {
    symlinkSync("a.ts", join(cwd, "link.ts"));
    assert.match(run("link.ts").stderr, /symbolic links/);
  }
  const skills = JSON.parse(readFileSync(new URL("../docs/offline-skills.json", import.meta.url), "utf8"));
  assert.match(skills["typescript-feedback"].command, /scripts\/language-feedback\.mjs/);
});
