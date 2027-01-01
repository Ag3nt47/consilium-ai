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
  assert.match(workflow, /ProductName -ne \$expectedProduct/);
  assert.match(workflow, /ProductVersion -ne \$expected/);
  assert.match(workflow, /actions\/upload-artifact@v7/);
  assert.match(workflow, /retention-days: 14/);
});

test("the separate portable artifact copies the smoke-tested exact candidate executable", () => {
  const collectAt = workflow.indexOf("- name: Collect and hash the verified portable candidate");
  const firstUploadAt = workflow.indexOf("- uses: actions/upload-artifact@v7");
  const collect = workflow.slice(collectAt, firstUploadAt);
  assert.ok(collectAt > workflow.indexOf("- name: Verify installed candidate behavior"));
  assert.ok(firstUploadAt > collectAt, "neither artifact can be available before hash parity is verified");
  assert.ok(workflow.indexOf("name: Consilium-Windows-candidate-${{ needs.verify.outputs.sha }}") > firstUploadAt);
  assert.ok(workflow.indexOf("name: Consilium-Windows-portable-candidate-${{ needs.verify.outputs.sha }}") > firstUploadAt);
  assert.match(collect, /Get-Item -LiteralPath 'src-tauri\/target\/release\/consilium\.exe'/);
  assert.match(collect, /Get-Item -LiteralPath \(Join-Path \$env:LOCALAPPDATA 'Consilium\/consilium\.exe'\)/);
  assert.match(collect, /\$installedHash -cne \$builtHash/);
  assert.match(collect, /\$marker = '__TAURI_BUNDLE_TYPE_VAR_UNK'/);
  assert.match(collect, /GetBytes\('__TAURI_BUNDLE_TYPE_VAR_NSS'\)/);
  assert.match(collect, /Latin1\.GetString\(\$builtBytes\)\.IndexOf\(\$marker, \[StringComparison\]::Ordinal\)/);
  assert.match(collect, /\[Array\]::Copy\(\$nsisMarker, 0, \$builtBytes, \$markerOffset, \$nsisMarker\.Length\)/);
  assert.match(collect, /\$installedHash -cne \$expectedHash/);
  assert.match(collect, /Copy-Item -LiteralPath \$installed\.FullName -Destination \$out/);
  assert.match(collect, /\$hash -cne \$installedHash/);
  assert.match(workflow, /Get-ChildItem -LiteralPath src-tauri\/target\/release\/bundle\/nsis -File/);
  assert.match(workflow, /\$installers\.Count -ne 1/);
  assert.match(collect, /Set-Content -LiteralPath candidate-portable\/SHA256SUMS\.txt/);
  assert.match(collect, /Copy-Item -LiteralPath candidate\/CANDIDATE_COMMIT\.txt -Destination candidate-portable\/CANDIDATE_COMMIT\.txt/);
  assert.match(workflow, /name: Consilium-Windows-candidate-\$\{\{ needs\.verify\.outputs\.sha \}\}\s+path: \|\s+candidate\/Consilium-Windows-Setup\.exe\s+candidate\/SHA256SUMS\.txt\s+candidate\/CANDIDATE_COMMIT\.txt\s+if-no-files-found: error\s+retention-days: 14/);
  assert.match(workflow, /name: Consilium-Windows-portable-candidate-\$\{\{ needs\.verify\.outputs\.sha \}\}\s+path: \|\s+candidate-portable\/consilium\.exe\s+candidate-portable\/SHA256SUMS\.txt\s+candidate-portable\/CANDIDATE_COMMIT\.txt\s+if-no-files-found: error\s+retention-days: 14/);
});

test("feature acceptance is separate from building and only runs an exact verified hosted artifact", () => {
  const feature = readFileSync(fileURLToPath(new URL("../.github/workflows/windows-feature-acceptance.yml", import.meta.url)), "utf8");
  assert.match(workflow, /verify:\s+if: inputs\.feature == 'build-candidate'/);
  assert.match(workflow, /acceptance:\s+if: inputs\.feature != 'build-candidate'\s+uses: \.\/\.github\/workflows\/windows-feature-acceptance\.yml/);
  assert.match(feature, /^permissions:\n\s+contents: read\n\s+actions: read/m);
  assert.doesNotMatch(feature, /contents:\s*write|secrets: inherit|self-hosted/);
  assert.match(feature, /RUNNER_ENVIRONMENT -ne 'github-hosted'/);
  assert.match(feature, /\$run\.path -cne '\.github\/workflows\/windows-candidate\.yml'/);
  assert.match(feature, /\$run\.head_repository\.full_name -cne \$env:GITHUB_REPOSITORY/);
  assert.match(feature, /\$run\.conclusion -ne 'success'/);
  assert.match(feature, /\$commit -cne \$env:CANDIDATE_SHA/);
  assert.match(feature, /\$actual -cne \$expected/);
  assert.match(feature, /Consilium-Windows-portable-candidate-\$env:CANDIDATE_SHA/);
  assert.match(feature, /Consilium-Windows-candidate-\$env:CANDIDATE_SHA/);
  assert.match(feature, /name: Consilium-Windows-feature-receipt-\$\{\{ inputs\.candidate_sha \}\}-\$\{\{ inputs\.feature \}\}/);
});
