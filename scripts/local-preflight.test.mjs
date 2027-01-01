import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import "./diagnostic-cases.mjs";
import "./docx-cases.mjs";
import "./language-feedback.test.mjs";

const script = fileURLToPath(new URL("./local-preflight.mjs", import.meta.url));

test("changed-source preflight selects a bounded worktree scope without staging files", () => {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-changed-preflight-"));
  const git = (...args) => {
    const result = spawnSync("git", args, { cwd, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout;
  };
  const write = (file, content) => writeFileSync(join(cwd, file), content);
  const check = () => spawnSync(process.execPath, [script, "--json", "--changed"], { cwd, encoding: "utf8" });
  const clean = (count) => {
    const result = check();
    assert.equal(result.status, 0, result.stderr || result.stdout);
    assert.equal(JSON.parse(result.stdout).syntaxChecked, count);
  };
  const commit = () => git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", // consilium-allow-secret-scan (reserved fixture email)
    "-c", "commit.gpgsign=false", "commit", "-qm", "Source fixture");

  try {
    git("init", "-q");
    clean(0);
    write(".gitignore", "ignored.ts\n");
    write(".gitattributes", "generated.ts linguist-generated\n");
    write("tracked.ts", "const value = 0;\n");
    write("removed.ts", "const old = 0;\n");
    git("add", "--", ".gitattributes", ".gitignore", "tracked.ts", "removed.ts");
    clean(2);
    commit();
    clean(0);

    write("staged.ts", "const staged = 1;\n");
    git("add", "--", "staged.ts");
    write("tracked.ts", "const value = 1;\r\n");
    rmSync(join(cwd, "removed.ts"));
    write("new file.ts", "const bad = ;\n");
    write("ignored.ts", "const ignored = ;\n");
    write("generated.ts", "const generated = ;\n");
    write("notes.txt", "Not a source file \n");

    const before = git("status", "--porcelain=v1");
    const failed = check();
    assert.equal(failed.status, 1, failed.stderr || failed.stdout);
    const report = JSON.parse(failed.stdout);
    assert.equal(report.syntaxChecked, 3);
    assert.deepEqual(report.patchErrors, []);
    assert.equal(report.syntaxErrors.length, 1);
    assert.equal(report.syntaxErrors[0].path, "new file.ts");
    assert.match(report.syntaxErrors[0].message, /Parse error at 1:/);
    assert.equal(git("status", "--porcelain=v1"), before);

    for (let index = 0; index < 14; index++) write(`extra-${index}.ts`, "export {};\n");
    const oversized = check();
    assert.equal(oversized.status, 2, oversized.stderr || oversized.stdout);
    assert.match(oversized.stderr, /17 changed source files.*current task explicitly/);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

test("preflight stays in the linked AI worktree even when a launcher exports the main checkout", () => {
  const root = mkdtempSync(join(tmpdir(), "consilium-preflight-worktrees-"));
  const main = join(root, "main"), copy = join(root, "AI copy");
  mkdirSync(main);
  const clean = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.toUpperCase().startsWith("GIT_")));
  const git = (cwd, ...args) => {
    const result = spawnSync("git", args, { cwd, env: clean, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout;
  };
  try {
    git(main, "init", "-q");
    mkdirSync(join(main, "src"));
    writeFileSync(join(main, "src", "sample.ts"), "export const value = 1;\n");
    git(main, "add", "src/sample.ts");
    git(main, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", // consilium-allow-secret-scan (reserved fixture email)
      "-c", "commit.gpgsign=false", "commit", "-qm", "Source fixture");
    git(main, "worktree", "add", "-q", "-b", "consilium/scout", copy);
    writeFileSync(join(copy, "src", "sample.ts"), "export const value = ;\n");
    git(copy, "add", "src/sample.ts");
    const before = git(copy, "status", "--porcelain=v1");
    const env = { ...clean, GIT_CEILING_DIRECTORIES: root, GIT_DIR: join(main, ".git"), GIT_WORK_TREE: main,
      GIT_INDEX_FILE: join(main, ".git", "index"), GIT_COMMON_DIR: join(main, ".git") };
    const check = (cwd, file) => spawnSync(process.execPath, [script, "--json", file], { cwd, env, encoding: "utf8" });
    for (const selection of ["--changed", "sample.ts"]) {
      const result = check(join(copy, "src"), selection);
      assert.equal(result.status, 1, result.stderr || result.stdout);
      const report = JSON.parse(result.stdout);
      assert.equal(report.syntaxChecked, 1);
      assert.equal(report.syntaxErrors[0].path, join("src", "sample.ts"));
    }
    const elsewhere = check(copy, join(main, "src", "sample.ts"));
    assert.equal(elsewhere.status, 2);
    assert.match(elsewhere.stderr, /inside the current Git worktree/);
    const outside = check(root, "--changed");
    assert.equal(outside.status, 2);
    assert.match(outside.stderr, /from a Git worktree/);
    assert.equal(git(copy, "status", "--porcelain=v1"), before);
    assert.equal(git(main, "status", "--porcelain=v1"), "");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

// This fixture parses TypeScript. CI runs this suite after npm ci.
test("task preflight covers committed and pending edits from the exact starting commit", (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-task-check-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => {
    const result = spawnSync("git", ["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", // consilium-allow-secret-scan (reserved fixture email)
      "-c", "commit.gpgsign=false", ...args], { cwd, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim();
  };
  const write = (name, content) => writeFileSync(join(cwd, name), content);
  const check = (...args) => spawnSync(process.execPath, [script, "--json", ...args], { cwd, encoding: "utf8" });
  git("init", "-q");
  write("included.ts", "export const x = 1;\n");
  write(".gitattributes", "generated.ts linguist-generated\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  const base = git("rev-parse", "HEAD");
  git("checkout", "-qb", "sibling");
  git("commit", "--allow-empty", "-qm", "Other task");
  const sibling = git("rev-parse", "HEAD");
  git("checkout", "-qb", "task", base);
  write("included.ts", "export const x = ;\n");
  write("whitespace.ts", "const local = 1; \n");
  write("generated.ts", "const ignored = ;\n");
  git("add", ".");
  git("commit", "-qm", "Task changes");
  const head = git("rev-parse", "HEAD");
  write("staged.ts", "export const value = 4;\n");
  git("add", "staged.ts");
  write("working.ts", "const valid = 3;\n");
  const before = git("status", "--porcelain=v1");
  const pending = check("--changed");
  assert.equal(pending.status, 0, pending.stderr || pending.stdout);
  assert.equal(JSON.parse(pending.stdout).syntaxChecked, 2);
  const result = check("--since", base);
  assert.equal(result.status, 1, result.stderr || result.stdout);
  const report = JSON.parse(result.stdout);
  assert.equal(report.baseCommit, base);
  assert.equal(report.checkedHead, head);
  assert.equal(report.syntaxChecked, 4);
  assert.deepEqual(report.syntaxErrors.map(({ path }) => path), ["included.ts"]);
  assert.match(report.patchErrors[0], /whitespace\.ts:1: trailing whitespace/);
  assert.equal(git("status", "--porcelain=v1"), before);
  for (const invalid of [sibling, "HEAD", base.slice(0, 8), "0".repeat(base.length)]) {
    const refused = check("--since", invalid);
    assert.equal(refused.status, 2, refused.stderr || refused.stdout);
    assert.equal(refused.stdout, "");
    assert.match(refused.stderr, /full commit ID/);
  }
  write("included.ts", "export const x = 1;\n");
  write("whitespace.ts", "const local = 1;\n");
  const repaired = check("--since", base);
  assert.equal(repaired.status, 0, repaired.stderr || repaired.stdout);
  assert.equal(JSON.parse(repaired.stdout).syntaxChecked, 3);
});
