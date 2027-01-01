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

test("task preflight checks ancestry without loading a parser in a documentation-only project", (t) => {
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
  write("README.md", "Before\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  const base = git("rev-parse", "HEAD");
  git("checkout", "-qb", "sibling");
  git("commit", "--allow-empty", "-qm", "Other task");
  const sibling = git("rev-parse", "HEAD");
  git("checkout", "-qb", "task", base);
  write("README.md", "After\n");
  git("commit", "-qam", "Documentation");
  const accepted = check("--since", base);
  assert.equal(accepted.status, 0, accepted.stderr || accepted.stdout);
  const report = JSON.parse(accepted.stdout);
  assert.equal(report.baseCommit, base);
  assert.equal(report.checkedHead, git("rev-parse", "HEAD"));
  assert.equal(report.syntaxChecked, 0);
  for (const reference of [sibling, "HEAD", base.slice(0, 8)]) {
    const refused = check("--since", reference);
    assert.equal(refused.status, 2);
    assert.equal(refused.stdout, "");
    assert.match(refused.stderr, /full commit ID/);
  }
});
