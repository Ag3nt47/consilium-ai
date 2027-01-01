import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const root = new URL("../", import.meta.url);
const bashTool = new URL("../docs/local-skills/tools/docs-search.sh", import.meta.url);
const powershellTool = new URL("../docs/local-skills/tools/docs-search.ps1", import.meta.url);

function fixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-docs-search-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  return cwd;
}

function packageFile(cwd, name, file, text) {
  const folder = join(cwd, "node_modules", name);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, file), text);
}

function runBash(cwd, name, package) {
  return spawnSync("bash", [bashTool.pathname, name, package], { cwd, encoding: "utf8" });
}

test("docs-search finds definitions that exist only in CommonJS TypeScript declarations", (t) => {
  const cwd = fixture(t);
  packageFile(cwd, "tinyglobby", "index.d.cts", "declare function convertPathToPattern(input: string): string;\n");
  const result = runBash(cwd, "convertPathToPattern", "tinyglobby");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /index\.d\.cts/);
  assert.match(result.stdout, /RESULT: 1 definition/);
});

test("docs-search distinguishes a .cts definition from a mention", (t) => {
  const cwd = fixture(t);
  packageFile(cwd, "commonjs-demo", "index.cts", "export function onlyCts() { return true; }\n");
  packageFile(cwd, "mention-demo", "index.cts", "const reference = onlyMentioned;\n");
  const found = runBash(cwd, "onlyCts", "commonjs-demo");
  assert.equal(found.status, 0, found.stderr);
  assert.match(found.stdout, /RESULT: 1 definition/);
  assert.match(found.stdout, /index\.cts/);
  const mentioned = runBash(cwd, "onlyMentioned", "mention-demo");
  assert.equal(mentioned.status, 0, mentioned.stderr);
  assert.match(mentioned.stdout, /MENTIONED ONLY/);
  assert.match(mentioned.stdout, /index\.cts/);
});

test("the PowerShell packaged tool keeps the same CommonJS declaration coverage", () => {
  const source = readFileSync(powershellTool, "utf8");
  assert.match(source, /"\\*\.cts"/);
});
