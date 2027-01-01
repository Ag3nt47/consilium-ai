import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(new URL("../scripts/local-preflight.mjs", import.meta.url));

test("preflight checks unstaged new files and accepts clean CRLF", () => {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-preflight-"));
  try {
    const git = (...args) => {
      const result = spawnSync("git", args, { cwd, encoding: "utf8" });
      assert.equal(result.status, 0, result.stderr);
    };
    git("init", "-q");
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", // consilium-allow-secret-scan (reserved fixture email)
      "commit", "--allow-empty", "-qm", "Initial commit");
    writeFileSync(join(cwd, "new file.txt"), "clean\r\n");
    const preflight = () => spawnSync(process.execPath, [script, "new file.txt"], { cwd, encoding: "utf8" });
    const clean = preflight();
    assert.equal(clean.status, 0, clean.stderr);
    writeFileSync(join(cwd, "new file.txt"), "private fixture text \r\n");
    const dirty = preflight();
    assert.equal(dirty.status, 1, dirty.stderr);
    assert.match(dirty.stderr, /new file\.txt:1: trailing whitespace/);
    assert.doesNotMatch(dirty.stderr, /private fixture text/);
    const machine = spawnSync(process.execPath, [script, "--json", "new file.txt"], { cwd, encoding: "utf8" });
    assert.equal(machine.status, 1);
    assert.equal(machine.stderr, "");
    const report = JSON.parse(machine.stdout);
    assert.equal(report.ok, false);
    assert.equal(report.syntaxChecked, 0);
    assert.equal(report.patchErrors.length, 1);
    assert.match(report.patchErrors[0], /new file\.txt:1: trailing whitespace/);
    assert.deepEqual(report.syntaxErrors, []);
    git("-c", "core.autocrlf=false", "add", "--", "new file.txt");
    git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false", // consilium-allow-secret-scan (reserved fixture email)
      "commit", "-qm", "Track CRLF fixture");
    writeFileSync(join(cwd, "new file.txt"), "updated clean\r\n");
    assert.equal(preflight().status, 0);
    writeFileSync(join(cwd, "new file.txt"), "updated with trailing space \r\n");
    const trackedDirty = preflight();
    assert.equal(trackedDirty.status, 1);
    assert.match(trackedDirty.stderr, /new file\.txt:1: trailing whitespace/);
    assert.doesNotMatch(trackedDirty.stderr, /updated with trailing space/);
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
});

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
