#!/usr/bin/env node
// Build strictly from the desktop app's reviewed list. Never enumerate the local skill library.
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, writeFileSync } from "node:fs";

const directory = new URL("../docs/local-skills/", import.meta.url);
const manifest = new URL("../src-tauri/src/skills.rs", import.meta.url);

function regular(file, optional = false) {
  const info = lstatSync(file, { throwIfNoEntry: !optional });
  if (info && !info.isFile()) throw new Error(`Expected a regular file at ${file.pathname}`);
  return file;
}

function bundledNames() {
  const rust = readFileSync(regular(manifest), "utf8");
  const list = /const BUILT_IN\b[^=]*=\s*&\[([\s\S]*?)\];/.exec(rust)?.[1];
  if (!list) throw new Error("Could not find the built-in runbook list.");
  const entries = /\(\s*"(kit-[a-z0-9-]+\.md)"\s*,\s*include_str!\(\s*"\.\.\/\.\.\/docs\/local-skills\/\1"\s*\)\s*,?\s*\)/g;
  const names = Array.from(list.matchAll(entries), (match) => match[1]).sort();
  if (!names.length || new Set(names).size !== names.length || names.length !== list.match(/docs\/local-skills\//g)?.length) {
    throw new Error("Check the built-in runbook names and include paths before rebuilding.");
  }
  return names;
}

function describe(file) {
  const bytes = readFileSync(regular(new URL(file, directory)));
  const lines = bytes.toString("utf8").split(/\r?\n/).slice(0, 12).map((line) => line.trim()).filter(Boolean);
  const id = file.slice(0, -3);
  const title = lines[0]?.startsWith("# ") ? lines[0].slice(2) : id.slice(4).replaceAll("-", " ");
  const summary = lines.find((line) => !/^(#|---|keywords:)/i.test(line));
  const terms = lines.find((line) => /^keywords:/i.test(line))?.slice(9) ?? "";
  const keywords = terms.split(",").map((term) => term.trim().toLowerCase()).filter(Boolean);
  if (!summary || !keywords.length) throw new Error(`Expected a summary and keywords in ${file}`);
  const sha256 = createHash("sha256").update(bytes).digest("hex");
  return { id, file, title, summary, keywords, licence: "MIT", sha256 };
}

function render(entries) {
  const plain = (value) => value.replace(/[\\`*_[\]<>]/g, "\\$&");
  const sections = entries.map(({ id, file, title, summary, keywords, sha256 }) => [
    `### [${plain(title)}](./${file})`,
    `${summary === title ? "" : plain(summary) + " "}\`${id}\``,
    `Keywords · ${plain(keywords.join(", "))}`,
    `SHA-256 · \`${sha256}\``,
  ].join("\n\n"));
  return [
    "# Public skill index",
    `${entries.length} [MIT-licensed](../../LICENSE) runbooks ship with Consilium. Search this page by task or keyword, then follow a title to read the Markdown.`,
    "The [JSON catalog](./index.json) lists each source file and its SHA-256 checksum before Consilium fills in local tool paths. Compare a download with the index from the same revision.",
    "Personal runbooks and [vault entries](../SKILL_VAULT.md) stay on your computer.",
    ...sections,
  ].join("\n\n") + "\n";
}

function run() {
  const args = process.argv.slice(2);
  if (args.length > 1 || (args.length && !["--check", "--write"].includes(args[0]))) {
    throw new Error("Usage: node scripts/public-skills.mjs [--check | --write]");
  }
  for (const path of ["docs", "docs/local-skills", "src-tauri", "src-tauri/src"]) {
    if (!lstatSync(new URL("../" + path, import.meta.url)).isDirectory()) throw new Error(`Expected a regular directory at ${path}`);
  }
  const entries = bundledNames().map(describe);
  const outputs = [
    ["index.json", JSON.stringify(entries, null, 2) + "\n"],
    ["README.md", render(entries)],
  ];
  for (const [file, content] of outputs) {
    const url = regular(new URL(file, directory), true);
    if (args[0] === "--write") writeFileSync(url, content);
    else if (readFileSync(url, "utf8") !== content) {
      throw new Error(`Stale docs/local-skills/${file}. Run node scripts/public-skills.mjs --write and review the changes.`);
    }
  }
  console.log(`Public skill index · ${entries.length} bundled runbooks`);
}

try { run(); } catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
