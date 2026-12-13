import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";

const workflow = readFileSync(
  fileURLToPath(new URL("../.github/workflows/windows-candidate.yml", import.meta.url)),
  "utf8",
);

test("candidate installer workflow is manual and repository-read-only", () => {
  assert.match(workflow, /^\s*workflow_dispatch:/m);
  assert.match(workflow, /^permissions:\n\s+contents: read\n\s+actions: read/m);
  assert.doesNotMatch(workflow, /contents:\s*write/);
  assert.doesNotMatch(workflow, /release (create|edit|upload)/);
});

test("candidate installer requires an exact commit with successful CI", () => {
  assert.match(workflow, /\^\[0-9a-f\]\{40\}\$/);
  assert.match(workflow, /commits\/\$CANDIDATE_SHA/);
  assert.match(workflow, /workflows\/ci\.yml\/runs/);
  assert.match(workflow, /\.head_sha == \\"\$CANDIDATE_SHA\\"/);
  assert.match(workflow, /\.conclusion == \\"success\\"/);
  assert.match(workflow, /ref: \$\{\{ needs\.verify\.outputs\.sha \}\}/);
  assert.match(workflow, /persist-credentials: false/);
});

test("candidate installer cannot write to the shared Rust build cache", () => {
  assert.match(
    workflow,
    /uses: Swatinem\/rust-cache@v2\s+with:\s+workspaces: src-tauri\s+key:.*\s+#[^\n]*\n\s+#[^\n]*\n\s+save-if: false/,
  );
});

test("candidate installer is hashed, smoke-tested, and uploaded without publication", () => {
  assert.match(workflow, /Get-FileHash .* -Algorithm SHA256/);
  assert.match(workflow, /SHA256SUMS\.txt/);
  assert.match(workflow, /CANDIDATE_COMMIT\.txt/);
  assert.match(workflow, /windows-preview-instance-smoke\.ps1 -Installer \$installer\.Path/);
  assert.match(workflow, /ProductVersion -ne \$expected/);
  assert.match(workflow, /actions\/upload-artifact@v7/);
  assert.match(workflow, /retention-days: 14/);
});
