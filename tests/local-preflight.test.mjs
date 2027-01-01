import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, readFileSync, readlinkSync, symlinkSync, writeFileSync } from "node:fs";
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

function taskFixture(t) {
  const cwd = mkdtempSync(join(tmpdir(), "consilium-task-check-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const runGit = (...args) => spawnSync("git", ["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", // consilium-allow-secret-scan (reserved fixture email)
    "-c", "commit.gpgsign=false", ...args], { cwd, encoding: "utf8" });
  const git = (...args) => {
    const result = runGit(...args);
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.trim();
  };
  const write = (name, content) => writeFileSync(join(cwd, name), content);
  const check = (...args) => spawnSync(process.execPath, [script, "--json", ...args], { cwd, encoding: "utf8" });
  git("init", "-q");
  return { cwd, write, runGit, git, check };
}

test("task preflight checks ancestry without loading a parser in a documentation-only project", (t) => {
  const { write, git, check } = taskFixture(t);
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

test("a clean-looking merge conflict stops automatic checks and only the affected explicit scope", (t) => {
  const { write, runGit, git, check } = taskFixture(t);
  write("item1.sh", "value=base\n");
  write("item[1].sh", "value=unrelated\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  const base = git("rev-parse", "HEAD");
  git("checkout", "-qb", "other-edit");
  write("item1.sh", "value=other\n");
  git("commit", "-qam", "Other edit");
  git("checkout", "-qb", "this-edit", base);
  write("item1.sh", "value=mine\n");
  git("commit", "-qam", "My edit");
  assert.equal(runGit("merge", "--no-edit", "other-edit").status, 1);
  git("checkout", "--ours", "--", "item1.sh");
  const before = git("ls-files", "--stage");
  assert.match(git("ls-files", "--unmerged"), /item1\.sh/);
  for (const args of [["--changed"], ["--since", base], ["item1.sh"], ["item[1].sh", "item1.sh"]]) {
    const blocked = check(...args);
    assert.equal(blocked.status, 2, blocked.stderr || blocked.stdout);
    assert.equal(blocked.stdout, "");
    assert.match(blocked.stderr, /conflict/i);
    assert.doesNotMatch(blocked.stderr, /value=|item1\.sh/);
  }
  const unrelated = check("item[1].sh");
  assert.equal(unrelated.status, 0, unrelated.stderr || unrelated.stdout);
  assert.equal(JSON.parse(unrelated.stdout).syntaxChecked, 1);
  assert.equal(git("ls-files", "--stage"), before);
  git("add", "--", "item1.sh");
  assert.equal(check("--changed").status, 0);
  assert.equal(check("item1.sh").status, 0);
});

test("explicit preflight distinguishes broken links from tracked deletions", { skip: process.platform === "win32" && "symlink creation requires Windows privileges" }, (t) => {
  const { cwd, write, git, check } = taskFixture(t);
  write("owned.css", ".before {}\n");
  write("other.css", ".after {}\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  const file = join(cwd, "owned.css");
  rmSync(file);
  const deletion = check("owned.css");
  assert.equal(deletion.status, 0, deletion.stderr);
  assert.equal(JSON.parse(deletion.stdout).syntaxChecked, 0);

  for (const target of ["private-missing.css", "owned.css"]) {
    symlinkSync(target, file);
    const before = git("status", "--porcelain=v1");
    const refused = check("owned.css");
    assert.equal(refused.status, 2, refused.stderr || refused.stdout);
    assert.equal(refused.stdout, "");
    assert.match(refused.stderr, /symbolic link/i);
    assert.doesNotMatch(refused.stderr, /private-missing|owned\.css/);
    assert.equal(readlinkSync(file), target);
    assert.equal(git("status", "--porcelain=v1"), before);
    rmSync(file);
  }

  symlinkSync("other.css", file);
  const valid = check("owned.css");
  assert.equal(valid.status, 0, valid.stderr);
  assert.equal(JSON.parse(valid.stdout).syntaxChecked, 1);
  assert.equal(readFileSync(file, "utf8"), ".after {}\n");
});

test("a deleted folder cannot stand in for a single tracked deletion", (t) => {
  const { cwd, write, git, check } = taskFixture(t);
  mkdirSync(join(cwd, "nested"));
  write("nested/note.txt", "tracked\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  rmSync(join(cwd, "nested"), { recursive: true });
  const before = git("status", "--porcelain=v1");
  const folder = check("nested");
  assert.equal(folder.status, 2, folder.stderr || folder.stdout);
  assert.equal(folder.stdout, "");
  assert.match(folder.stderr, /tracked deletion/);
  const file = check(join("nested", "note.txt"));
  assert.equal(file.status, 0, file.stderr || file.stdout);
  assert.equal(JSON.parse(file.stdout).syntaxChecked, 0);
  assert.equal(git("status", "--porcelain=v1"), before);
});

test("launcher pathspec settings cannot turn generated files into task sources", (t) => {
  const { cwd, write, git } = taskFixture(t);
  write(".gitattributes", "generated.css linguist-generated\n");
  write("generated.css", ".base {}\n");
  git("add", ".");
  git("commit", "-qm", "Generated files");
  const base = git("rev-parse", "HEAD");
  write("generated.css", ".incomplete {\n");
  write("ordinary.css", ".valid {}\n");
  const check = (...args) => spawnSync(process.execPath, [script, "--json", ...args], {
    cwd, encoding: "utf8", env: { ...process.env, GIT_LITERAL_PATHSPECS: "1" },
  });
  for (const args of [["--changed"], ["--since", base]]) {
    const report = check(...args);
    assert.equal(report.status, 0, report.stderr || report.stdout);
    assert.equal(JSON.parse(report.stdout).syntaxChecked, 1);
  }
  assert.equal(check("generated.css").status, 1, "the explicit file still gets checked");
});

test("explicit generated attributes keep tracked and new outputs out of the source limit", (t) => {
  const { write, git, check } = taskFixture(t);
  write(".gitattributes", "output-*.css linguist-generated=true\noutput-source.css linguist-generated=false\n");
  write("output-tracked.css", ".base {}\n");
  git("add", ".");
  git("commit", "-qm", "Base");
  const base = git("rev-parse", "HEAD");
  write("output-tracked.css", ".incomplete {\n");
  git("commit", "-qam", "Generated change");
  for (let i = 0; i < 16; i++) write(`output-${i}.css`, ".incomplete {\n");
  git("add", "output-0.css");
  write("output-source.css", ".incomplete {\n");
  const before = git("status", "--porcelain=v1");
  for (const args of [["--changed"], ["--since", base]]) {
    const result = check(...args);
    assert.equal(result.status, 1, result.stderr || result.stdout);
    const report = JSON.parse(result.stdout);
    assert.equal(report.syntaxChecked, 1);
    assert.deepEqual(report.syntaxErrors.map(({ path }) => path), ["output-source.css"]);
  }
  assert.equal(check("output-tracked.css").status, 1, "an explicit check still reads the generated source");
  assert.equal(git("status", "--porcelain=v1"), before);
});
