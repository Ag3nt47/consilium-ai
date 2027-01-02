import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { createAuditFixture, gradeAudit } from "../scripts/windows-environment-audit.mjs";

function report() {
  return { tools: "TOOLS (2 FOUND)", text: ["windows · x86_64", "project · main · 1 changed",
    "git", " · File found", "node · File found",
    ...Array.from({ length: 16 }, (_, i) => "tool" + i + " · Unavailable"),
    "@scope/trial", " · Requested ^1 · Locked 1.2.3 · Installed 1.2.2", " · Installed version differs",
    "alpha", " · Requested ^3 · Locked 3.1.0 · Installed 3.1.0", " · Lockfile mismatch",
    "registry.local/library/test-ai:trial"] };
}

test("the Windows audit grader joins WebView text and keeps both dependency warnings with their packages", () => {
  assert.deepEqual(gradeAudit(report()), { found: 2, trackedChanges: 1, dependencies: 2, manifests: 1 });
  for (const change of [
    r => { r.tools = "Tools (3 found)"; },
    r => { r.text[1] = "project · main · 2 changed"; },
    r => { r.text.pop(); },
    r => { r.text.push(" · Lockfile mismatch"); },
    r => {
      const a = r.text.indexOf(" · Installed version differs"), b = r.text.indexOf(" · Lockfile mismatch");
      [r.text[a], r.text[b]] = [r.text[b], r.text[a]];
    },
  ]) {
    const row = report();
    change(row);
    assert.throws(() => gradeAudit(row));
  }
});

test("the fixture checks ignored npm metadata and the model manifest even when Git status stays the same", t => {
  const dir = mkdtempSync(join(tmpdir(), "audit-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true, maxRetries: 5 }));
  const { root, snapshot } = createAuditFixture(dir);
  const baseline = snapshot();
  assert.equal(baseline.length, 12);
  for (const file of ["project/node_modules/alpha/package.json", "models/manifests/registry.local/library/test-ai/trial"]) {
    const path = join(root, file);
    const bytes = readFileSync(path);
    writeFileSync(path, '{"version":"8.0.0"}');
    assert.notDeepEqual(snapshot(), baseline);
    writeFileSync(path, bytes);
    assert.deepEqual(snapshot(), baseline);
  }
});
