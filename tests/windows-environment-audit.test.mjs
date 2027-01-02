import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { createAuditFixture, gradeAudit } from "../scripts/windows-environment-audit.mjs";

function sample() {
  const tools = ["git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell",
    "pwsh", "claude", "codex", "gemini", "agy", "ollama", "llama-cli", "llama-server", "rpc-server"];
  return {
    tools: "TOOLS (4 FOUND)",
    text: [
      "windows", "·", "x86_64", "audit-project · audit-main · 1 changed",
      ...tools.flatMap((tool, i) => ["•", tool, i < 4 ? "· File found" : "· Unavailable"]),
      "@scope/trial", " · Requested ^1 · Locked 1.2.3 · Installed 1.2.2", "· Installed version differs",
      "alpha", "· Requested ^3 · Locked 3.1.0 · Installed 3.1.0 · Lockfile mismatch",
      "registry.local/library/test-ai:trial",
    ],
  };
}

function change(from, to) {
  const report = sample();
  report.text = [report.text.join(" ").replace(from, to)];
  return report;
}

test("an installed audit can split names, punctuation and warnings across native text elements", () => {
  assert.deepEqual(gradeAudit(sample()), { found: 4, trackedChanges: 1, dependencies: 2, manifests: 1 });
  assert.equal(gradeAudit(change("windows · x86_64", "windows·x86_64")).found, 4);
});

test("wrong folder, branch, platform, tracked count or model cannot pass", () => {
  for (const [from, to] of [
    ["audit-project", "different-audit-project"], ["audit-project", "empty-default"], ["audit-main", "main"], ["1 changed", "2 changed"],
    ["windows", "linux"], ["test-ai:trial", "test-ai:trial2"],
  ]) assert.throws(() => gradeAudit(change(from, to)));
});

test("both dependency warnings must appear exactly once on the corresponding package", () => {
  for (const [from, to] of [
    ["1.2.2", "1.2.3"], ["^3", "^2"], ["alpha", "beta"],
    ["Installed version differs", "Lockfile mismatch"], ["Lockfile mismatch", ""],
    ["Lockfile mismatch", "Lockfile mismatch · Installed version differs"],
  ]) assert.throws(() => gradeAudit(change(from, to)));
});

test("tool count, distinct rows and installed prerequisites are checked together", () => {
  assert.throws(() => gradeAudit({ ...sample(), tools: "Tools (5 found)" }), /Tool total/);
  assert.throws(() => gradeAudit(change("node · File found", "node · Unavailable")), /Git and Node/);
  assert.throws(() => gradeAudit(change("cargo", "missing")), /Unexpected tool list/);
  assert.throws(() => gradeAudit(change("cargo", "rustc")), /Repeated tool/);
  assert.throws(() => gradeAudit(change("ollama · Unavailable", "")), /Incomplete tool/);
});

test("the fixture checks ignored npm metadata and the model manifest even when Git status stays the same", t => {
  const dir = mkdtempSync(join(tmpdir(), "audit-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 5 }));
  const { root, snapshot } = createAuditFixture(dir);
  const baseline = snapshot();
  assert.equal(baseline.length, 12);
  for (const file of ["audit-project/node_modules/alpha/package.json", "models/manifests/registry.local/library/test-ai/trial"]) {
    const path = join(root, file);
    const bytes = readFileSync(path);
    writeFileSync(path, '{"version":"8.0.0"}');
    assert.notDeepEqual(snapshot(), baseline);
    writeFileSync(path, bytes);
    assert.deepEqual(snapshot(), baseline);
  }
});

test("a scoped WebView range or leaf view can supply a complete report, never a composite", () => {
  const { text, tools } = sample();
  const range = [text.join("\r\n")];
  const partial = text.filter(part => !part.includes("File found"));
  assert.equal(gradeAudit({ tools, text: partial, range }).found, 4);
  assert.equal(gradeAudit({ tools, text: partial, range: [], leaves: text }).found, 4);
  assert.throws(() => gradeAudit({ tools, text: partial, range: text.slice(0, -1) }), /manifest/);
  assert.throws(() => gradeAudit({ tools, text: text.slice(0, 10), range: text.slice(10) }), /Incomplete/);
  assert.throws(() => gradeAudit({ ...change("cargo", "rustc"), range, leaves: text }), /Repeated/);
});

test("the audit refuses swapped warnings, duplicate rows, reordered tools and trailing model IDs", () => {
  const { text, tools } = sample();
  const swap = text.join(" ").replace("Installed version differs", "first")
    .replace("Lockfile mismatch", "Installed version differs").replace("first", "Lockfile mismatch");
  assert.throws(() => gradeAudit({ tools, text: [swap] }));
  assert.throws(() => gradeAudit({ tools, text: [...text, "git · File found"] }));
  assert.throws(() => gradeAudit({ tools, text: [...text, text.at(-1)] }));
  assert.throws(() => gradeAudit({ tools, text: [...text, "· File found"] }), /Unpaired/);
  assert.throws(() => gradeAudit(change("git · File found • gh", "gh · File found • git")), /Unexpected tool/);
  assert.throws(() => gradeAudit(change("Lockfile mismatch", "Lockfile mismatch Lockfile mismatch")));
});
