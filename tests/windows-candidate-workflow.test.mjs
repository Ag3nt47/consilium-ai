import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";

const workflow = readFileSync(
  fileURLToPath(new URL("../.github/workflows/windows-candidate.yml", import.meta.url)),
  "utf8",
);
const featureWorkflow = readFileSync(
  fileURLToPath(new URL("../.github/workflows/windows-feature-acceptance.yml", import.meta.url)),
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

test("window-control dispatch installs the exact candidate and validates the native receipt", () => {
  assert.match(workflow, /^\s+- computer-control$/m);
  assert.match(workflow, /uses: \.\/\.github\/workflows\/windows-feature-acceptance\.yml/);
  assert.match(featureWorkflow, /^permissions:\n\s+contents: read\n\s+actions: read/m);
  assert.doesNotMatch(featureWorkflow, /contents:\s*write/);
  assert.match(featureWorkflow, /'hivemind-idle','computer-control'/);
  const verify = featureWorkflow.indexOf("- name: Verify and download exact candidate");
  const install = featureWorkflow.indexOf("- name: Install exact candidate in hosted Windows profile");
  const provenance = featureWorkflow.indexOf("- name: Verify installed window-control candidate against its smoke-tested executable");
  const acceptance = featureWorkflow.indexOf("- name: Native window-control acceptance");
  const upload = featureWorkflow.indexOf("- uses: actions/upload-artifact@v7");
  assert(verify < install && install < provenance && provenance < acceptance && acceptance < upload);
  const proof = featureWorkflow.slice(provenance, acceptance);
  assert.match(proof, /inputs\.feature == 'computer-control'/);
  assert.match(proof, /Consilium-Windows-portable-candidate-\$env:CANDIDATE_SHA/);
  assert.match(proof, /gh run download \$env:CANDIDATE_RUN.*--name \$artifact/);
  assert.match(proof, /\$commit -cne \$env:CANDIDATE_SHA/);
  assert.match(proof, /\$portableHash -cne \$expected -or \$installedHash -cne \$expected/);
  const native = featureWorkflow.slice(acceptance, upload);
  assert.match(native, /node scripts\/windows-computer-control-candidate-smoke\.mjs --exe \$exe --candidate-commit \$env:CANDIDATE_SHA --receipt \$receipt/);
  assert.match(native, /\$evidence\.status -cne 'passed'/);
  assert.match(native, /\$evidence\.candidate_commit -cne \$env:CANDIDATE_SHA/);
  assert.match(native, /\$evidence\.executable_sha256 -cne \$installedHash/);
});
