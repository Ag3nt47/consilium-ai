import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");

test("the scanners and the sandbox are catalogue entries that Install all leaves out", async () => {
  const [catalog, page, api] = await Promise.all([
    read("src-tauri/src/toolbox.rs"),
    read("src/tools.tsx"),
    read("src/api.ts"),
  ]);

  for (const [name, source] of [
    ["Cisco Skill Scanner", "https://github.com/cisco-ai-defense/skill-scanner"],
    ["Cisco MCP Scanner", "https://github.com/cisco-ai-defense/mcp-scanner"],
    ["Sandbox Runtime", "https://github.com/anthropics/sandbox-runtime"],
    ["OSV-Scanner", "https://github.com/google/osv-scanner"],
    ["ast-grep", "https://github.com/ast-grep/ast-grep"],
    ["llmfit", "https://github.com/AlexsJones/llmfit"],
  ]) {
    assert.ok(catalog.includes(`name: "${name}"`), name);
    assert.ok(catalog.includes(`source: "${source}"`), source);
  }
  const singlyBody = catalog.match(/fn approved_singly\([^)]*\)\s*->\s*bool\s*\{([\s\S]*?)\n\}/)[1];
  for (const name of [
    "Cisco Skill Scanner",
    "Cisco MCP Scanner",
    "Sandbox Runtime",
    "OSV-Scanner",
    "ast-grep",
    "llmfit",
  ]) {
    assert.ok(singlyBody.includes(`"${name}"`), `approved_singly must include ${name}`);
  }
  assert.match(api, /approved_singly\?: boolean;/);

  // The same filter the page uses decides both the bulk message and the count on its button.
  const body = page.match(/export function installAllTools\([^)]*\)[^{]*\{([\s\S]*?)\n\}/)[1];
  assert.match(body, /!tool\.installed && !tool\.approved_singly/);
  assert.match(page, /const uninstalled = installAllTools\(tools \?\? \[\]\);/);
  const bulk = page.slice(page.indexOf("const installAll = "), page.indexOf("return (", page.indexOf("const installAll = ")));
  assert.doesNotMatch(bulk, /tools\b(?!\s*and)\??\.(filter|map)/, "the bulk message is built from the filtered list only");
  // Each of them still has its own Install button, which sends one pinned command.
  assert.match(page, /onClick=\{\(\) => send\(catalogInstallText\(tool\), tool\.name\)\}/);
});
