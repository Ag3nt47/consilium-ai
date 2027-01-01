import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(new URL("../scripts/offline-skills.mjs", import.meta.url));

function fixture(t) {
  const home = mkdtempSync(join(tmpdir(), "consilium-skill-review-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const dir = join(home, ".consilium", "skills");
  mkdirSync(dir, { recursive: true });
  const env = { ...process.env, HOME: home, USERPROFILE: home };
  const write = (name, content) => writeFileSync(join(dir, name + ".md"), content);
  const run = (...args) => spawnSync(process.execPath, [script, ...args], { env, encoding: "utf8" });
  return { run, write };
}

test("review hashes exactly the selected Markdown in first-choice order, including the last newline", (t) => {
  const { run, write } = fixture(t);
  write("build", "Read this first 🧭\n");
  write("other", "Private unselected text");
  const ids = ["runbook:build", "model-fit", "runbook:build"];
  const review = run("--review", ...ids);
  assert.equal(review.status, 0, review.stderr);
  assert.doesNotMatch(review.stdout, /Private unselected/);
  const result = JSON.parse(review.stdout);
  assert.deepEqual(result.ids, ["runbook:build", "model-fit"]);
  assert.match(result.markdown, /^## runbook:build\nRead this first 🧭\n\n## model-fit\n/);
  assert.equal(result.chars, [...result.markdown].length);
  assert.equal(result.bytes, Buffer.byteLength(result.markdown));
  assert.equal(result.sha256, createHash("sha256").update(result.markdown).digest("hex"));
  assert.equal(result.markdown, run("--export", ...ids).stdout);
  const exported = run("--export-reviewed", result.sha256, ...result.ids);
  assert.equal(exported.status, 0, exported.stderr);
  assert.equal(exported.stdout, result.markdown);

  const reordered = run("--export-reviewed", result.sha256, "model-fit", "runbook:build");
  assert.equal(reordered.status, 1);
  assert.equal(reordered.stdout, "");
  write("build", "Edited private text");
  const stale = run("--export-reviewed", result.sha256, ...result.ids);
  assert.equal(stale.status, 1);
  assert.equal(stale.stdout, "");
  assert.match(stale.stderr, /batch changed/);
  assert.doesNotMatch(stale.stderr, /Edited private/);
});

test("invalid and oversized reviewed batches never emit partial Markdown", (t) => {
  const { run, write } = fixture(t);
  write("first", "x".repeat(13_000));
  write("second", "y".repeat(12_000));
  write("ask", "Notes\n  rEqUeSt: do something\n");
  write("nel", "Notes\n\u0085rEqUeSt: continue?\n");
  write("invalid", Buffer.from([0xff]));
  for (const [args, error] of [
    [["--review", "runbook:first", "runbook:second"], /24,000/],
    [["--review", "model-fit", "runbook:ask"], /council request/],
    [["--review", "runbook:nel"], /council request/],
    [["--review", "model-fit", "runbook:invalid"], /encoding/i],
    [["--review", "model-fit", "runbook:missing"], /Unknown offline skill/],
    [["--export-reviewed", "abc", "model-fit"], /Usage/],
  ]) {
    const result = run(...args);
    assert.equal(result.status, 1, result.stderr);
    assert.equal(result.stdout, "");
    assert.match(result.stderr, error);
  }
});
