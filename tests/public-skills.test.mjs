import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../scripts/public-skills.mjs", import.meta.url));
const docs = new URL("../docs/local-skills/", import.meta.url);
const check = (file, flag) => execFileSync(process.execPath, [file, flag], { encoding: "utf8", stdio: "pipe" });

test("public Markdown and JSON are current and point to the same bundled files", () => {
  check(script, "--check");
  const catalog = JSON.parse(readFileSync(new URL("index.json", docs), "utf8"));
  const markdown = readFileSync(new URL("README.md", docs), "utf8");
  assert.ok(catalog.some(({ id, keywords }) => id === "kit-debug" && keywords.includes("traceback")));
  for (const { id, file, sha256, licence } of catalog) {
    assert.equal(file, id + ".md");
    assert.ok(markdown.includes(`](./${file})`));
    assert.equal(sha256, createHash("sha256").update(readFileSync(new URL(file, docs))).digest("hex"));
    assert.ok(markdown.includes(sha256));
    assert.equal(licence, "MIT");
  }
});

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "public-skills-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const folder = join(root, "docs", "local-skills");
  const generator = join(root, "scripts", "public-skills.mjs");
  const skill = join(folder, "kit-sample.md");
  const manifest = join(root, "src-tauri", "src", "skills.rs");
  for (const dir of [folder, join(root, "scripts"), join(root, "src-tauri", "src")]) mkdirSync(dir, { recursive: true });
  copyFileSync(script, generator);
  writeFileSync(manifest, 'const BUILT_IN: &[(&str, &str)] = &[("kit-sample.md", include_str!("../../docs/local-skills/kit-sample.md"))];');
  writeFileSync(skill, "# Sample\n\nA short example.\nKeywords: Sample, foo\n\nPrivate body marker.");
  writeFileSync(join(folder, "kit-other.md"), "# Unlisted\n\nPersonal marker.\nKeywords: private");
  return { generator, skill, folder };
}

test("generator omits unlisted Markdown and bodies and detects source or directory drift", (t) => {
  const { generator, skill, folder } = fixture(t);
  check(generator, "--write");
  check(generator, "--check");
  for (const file of ["README.md", "index.json"]) {
    const text = readFileSync(join(folder, file), "utf8");
    assert.match(text, /A short example/);
    assert.doesNotMatch(text, /marker|kit-other/i);
  }
  writeFileSync(skill, "A short example.\nKeywords: sample, foo\n\nChanged body.");
  assert.throws(() => check(generator, "--check"), /Stale.*index.json/);
  check(generator, "--write");
  writeFileSync(join(folder, "README.md"), "# Outdated");
  assert.throws(() => check(generator, "--check"), /Stale.*README.md/);
});

test("generator rejects symlinks in place of bundled files", { skip: process.platform === "win32" }, (t) => {
  const { generator, skill, folder } = fixture(t);
  unlinkSync(skill);
  symlinkSync(join(folder, "kit-other.md"), skill);
  assert.throws(() => check(generator, "--write"), /regular file/);
});
