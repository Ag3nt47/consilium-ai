import assert from "node:assert/strict";
import test from "node:test";
import { verifyReport } from "../scripts/windows-environment-audit.mjs";

function sample() {
  const tools = ["git", "gh", "node", "npm", "cargo", "rustc", "python", "python3", "powershell",
    "pwsh", "claude", "codex", "gemini", "agy", "ollama", "llama-cli", "llama-server", "rpc-server"];
  return {
    tools: "TOOLS (4 FOUND)",
    parts: [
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
  report.parts = [report.parts.join(" ").replace(from, to)];
  return report;
}

test("an installed audit can split names, punctuation and warnings across native text elements", () => {
  assert.equal(verifyReport(sample()), 4);
  assert.equal(verifyReport(change("windows · x86_64", "windows·x86_64")), 4);
});

test("wrong folder, branch, platform, tracked count or model cannot pass", () => {
  for (const [from, to] of [
    ["audit-project", "different-audit-project"], ["audit-project", "empty-default"], ["audit-main", "main"], ["1 changed", "2 changed"],
    ["windows", "linux"], ["test-ai:trial", "test-ai:trial2"],
  ]) assert.throws(() => verifyReport(change(from, to)));
});

test("both dependency warnings must appear exactly once on the corresponding package", () => {
  for (const [from, to] of [
    ["1.2.2", "1.2.3"], ["^3", "^2"], ["alpha", "beta"],
    ["Installed version differs", "Lockfile mismatch"], ["Lockfile mismatch", ""],
    ["Lockfile mismatch", "Lockfile mismatch · Installed version differs"],
  ]) assert.throws(() => verifyReport(change(from, to)));
});

test("tool count, distinct rows and installed prerequisites are checked together", () => {
  assert.throws(() => verifyReport({ ...sample(), tools: "Tools (5 found)" }), /Tool total/);
  assert.throws(() => verifyReport(change("node · File found", "node · Unavailable")), /Git and Node/);
  assert.throws(() => verifyReport(change("cargo", "missing")), /Unexpected tool list/);
  assert.throws(() => verifyReport(change("cargo", "rustc")), /Repeated tool/);
  assert.throws(() => verifyReport(change("ollama · Unavailable", "")), /Incomplete tool/);
});
