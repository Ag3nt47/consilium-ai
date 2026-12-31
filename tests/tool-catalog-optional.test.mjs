import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import test from "node:test";
import { runInNewContext } from "node:vm";

const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");

const additions = [
  ["OSV-Scanner", "https://github.com/google/osv-scanner"],
  ["ast-grep", "https://github.com/ast-grep/ast-grep"],
  ["MarkItDown", "https://github.com/microsoft/markitdown"],
  ["gguf-radar", "https://github.com/Root0ne/gguf-radar"],
  ["llmfit", "https://github.com/AlexsJones/llmfit"],
];

test("optional tools link to their own official source and require individual approval", async () => {
  const [catalog, page, api, demo, permissions] = await Promise.all([
    read("src-tauri/src/toolbox.rs"),
    read("src/tools.tsx"),
    read("src/api.ts"),
    read("src/demo.ts"),
    read("src-tauri/capabilities/default.json"),
  ]);

  const links = JSON.parse(permissions).permissions.find((p) => p.identifier === "opener:allow-open-url").allow;
  const single = catalog.match(/fn approved_singly\([^)]*\) -> bool \{([\s\S]*?)\n\}/)[1];
  for (const [name, source] of [
    ["Cisco Skill Scanner", "https://github.com/cisco-ai-defense/skill-scanner"],
    ["Cisco MCP Scanner", "https://github.com/cisco-ai-defense/mcp-scanner"],
    ["Sandbox Runtime", "https://github.com/anthropics/sandbox-runtime"],
    ...additions,
  ]) {
    const entry = catalog.split("CatalogTool {").find((row) => row.includes(`name: "${name}"`));
    assert.ok(entry?.includes(`source: "${source}"`), name);
    assert.ok(links.some((link) => link.url === source), source);
    assert.ok(single.includes(`"${name}"`), name);
  }
  for (const [name, source] of additions) {
    const entry = demo.split("\n").find((line) => line.includes(`name: "${name}", source: "${source}"`));
    assert.match(entry, /approved_singly: true/);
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

test("Install all skips every optional entry and an individual command round-trips through JSON", async () => {
  const page = await read("src/tools.tsx");
  const helpers = page.slice(page.indexOf("export function catalogInstallText"), page.indexOf("function askText"));
  const { installAllTools, catalogInstallText } = runInNewContext(
    stripTypeScriptTypes(helpers.replaceAll("export function", "function")) + "\n({installAllTools, catalogInstallText})",
  );
  const optional = additions.map(([name]) => ({ name, installed: null, approved_singly: true }));
  const ordinary = { name: "other", installed: null };
  assert.deepEqual(installAllTools([...optional, ordinary, { name: "present", installed: "/bin/tool" }]), [ordinary]);
  const command = 'python3 -m pip install --user "markitdown[pdf,docx,pptx,xlsx]==0.1.10"';
  const message = catalogInstallText({ name: "MarkItDown", install_command: command });
  assert.ok(message.startsWith("Install from the tool catalog: MarkItDown."));
  assert.equal(JSON.parse(message.split("INSTALL_COMMAND_JSON: ")[1]), command);
});
