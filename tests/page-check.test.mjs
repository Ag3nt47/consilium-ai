import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(new URL("../docs/local-skills/tools/page-check.sh", import.meta.url));

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "consilium-page-check-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const browser = join(root, "browser.sh");
  const marker = join(root, "browser-called");
  writeFileSync(browser, [
    "#!/bin/bash",
    "printf 'called\\n' >> \"$MARKER\"",
    "printf '%s' '<!doctype html><html lang=\"en\"><head><title>Fixture</title><meta name=\"viewport\" content=\"width=device-width\"></head><body><h1>Fixture</h1><p>Loaded.</p></body></html>'",
  ].join("\n") + "\n");
  chmodSync(browser, 0o755);
  const env = { ...process.env, PAGE_CHECK_BROWSER: browser, MARKER: marker };
  const run = (target) => spawnSync("bash", [script, target], { encoding: "utf8", env });
  return { marker, run };
}

test("page-check accepts a loopback page and reports the rendered fixture", (t) => {
  const { marker, run } = fixture(t);
  const result = run("http://localhost:4312/ok?tab=one");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Page: Fixture/);
  assert.match(result.stdout, /RESULT: OK/);
  assert.equal(readFileSync(marker, "utf8"), "called\n");
});

test("page-check rejects external and quoted loopback addresses before launching a browser", (t) => {
  const { marker, run } = fixture(t);
  for (const target of [
    "https://example.com/",
    'http://localhost:4312/ok" --bad',
    "http://localhost:4312/ok\nnext",
  ]) {
    const result = run(target);
    assert.equal(result.status, 2, target + ": " + result.stdout + "\n" + result.stderr);
    assert.equal(existsSync(marker), false, target);
  }
});
