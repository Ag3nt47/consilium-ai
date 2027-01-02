import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { createHash } from "node:crypto";
import { isAbsolute, join } from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import test from "node:test";

const script = fileURLToPath(new URL("../docs/local-skills/tools/page-check.sh", import.meta.url));

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "consilium-page-check-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const browser = join(root, "browser.sh");
  const marker = join(root, "browser-called");
  const argumentsFile = join(root, "browser-arguments");
  writeFileSync(browser, [
    "#!/bin/bash",
    "printf 'called\\n' >> \"$MARKER\"",
    "printf '%s\\n' \"$@\" > \"$ARGUMENTS_FILE\"",
    "printf '%s' '<!doctype html><html lang=\"en\"><head><title>Fixture</title><meta name=\"viewport\" content=\"width=device-width\"></head><body><h1>Fixture</h1><p>Loaded.</p></body></html>'",
  ].join("\n") + "\n");
  chmodSync(browser, 0o755);
  const env = { ...process.env, PAGE_CHECK_BROWSER: browser, MARKER: marker, ARGUMENTS_FILE: argumentsFile };
  const run = (target) => spawnSync("bash", [script, target], { encoding: "utf8", env });
  return { marker, argumentsFile, run };
}

test("page-check accepts a loopback page and reports the rendered fixture", (t) => {
  const { marker, argumentsFile, run } = fixture(t);
  const result = run("http://localhost:4312/ok?tab=one");
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /Page: Fixture/);
  assert.match(result.stdout, /RESULT: OK/);
  assert.equal(readFileSync(marker, "utf8"), "called\n");
  const args = readFileSync(argumentsFile, "utf8").trim().split("\n");
  assert.equal(args.filter(arg => arg === "--use-mock-keychain").length, process.platform === "darwin" ? 1 : 0);
  assert.equal(args.filter(arg => arg.startsWith("--user-data-dir=")).length, 1);
  assert(args.includes("--disable-background-networking"));
  assert(args.includes("--disable-extensions"));
  assert(args.includes("--disable-sync"));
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

const realBrowser = process.env.CONSILIUM_TEST_PAGE_BROWSER;
test("source page-check renders local browser cases without a real user profile", { skip: !realBrowser }, (t) => {
  assert(isAbsolute(realBrowser) && existsSync(realBrowser), "Expected an explicit trusted browser executable");
  assert(process.platform === "darwin" || process.platform === "linux", "This test runs the Bash tool");
  const root = mkdtempSync(join(tmpdir(), "consilium-page-real-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const env = { ...process.env, PAGE_CHECK_BROWSER: realBrowser };
  // Do not use the runner's regular browser profile; the production tool must supply its own.
  const page = "rendered fixture.html";
  const input = join(root, page);
  const html = (fault = false) =>
    '<!doctype html><html lang="en"><head><title>Local sample</title>'
    + '<meta name="viewport" content="width=device-width">'
    + '<meta http-equiv="Content-Security-Policy" content="default-src &apos;none&apos;; script-src &apos;unsafe-inline&apos;">'
    + '</head><body><h1></h1><script>document.querySelector("h1").textContent = '
    + '["Rendered","offline","fixture"].join(" ");'
    + (fault ? 'throw new Error("Synthetic page fault");' : '') + '</script></body></html>\n';
  const check = (target, expected, fragments) => {
    const result = spawnSync("/bin/bash", [script, target], {
      cwd: root, env, encoding: "utf8", timeout: 65_000, killSignal: "SIGKILL", maxBuffer: 256 * 1024,
    });
    assert.ifError(result.error);
    assert.equal(result.status, expected, result.stdout + "\n" + result.stderr);
    for (const fragment of fragments) assert(result.stdout.includes(fragment), "Missing " + fragment + ": " + result.stdout);
  };
  for (const [contents, exit, fragments] of [
    [html(), 0, ["Page: Local sample", "Rendered offline fixture", "Script errors: none", "RESULT: OK"]],
    [html(true), 1, ["Synthetic page fault", "RESULT: PROBLEMS"]],
    ["<html><body></body></html>\n", 1, ["page is blank", "RESULT: PROBLEMS"]],
  ]) {
    writeFileSync(input, contents);
    check(page, exit, fragments);
    assert.equal(readFileSync(input, "utf8"), contents);
  }
  check("https://example.invalid/", 2, ["own pages only"]);
  const digest = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");
  console.log("Verified real source page-check", process.platform, process.arch,
    "script SHA-256", digest(script), "browser SHA-256", digest(realBrowser));
});
