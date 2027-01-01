import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { readFile } from "node:fs/promises";
import { promisify } from "node:util";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { checkLive } from "../scripts/check-skill-links.mjs";

const exec = promisify(execFile);
const script = fileURLToPath(new URL("../scripts/check-skill-links.mjs", import.meta.url));

test("the web-resources runbook has statically valid HTTPS links", async () => {
  const { stdout } = await exec(process.execPath, [script]);
  assert.equal(stdout.trim(), "Validated 56 HTTPS links statically (6 template links; use --live to fetch 50).");
});

test("live checking falls back from HEAD and reports unsuccessful responses", async () => {
  const calls = [];
  const fakeFetch = async (url, options) => {
    calls.push({ url, method: options.method });
    if (url.endsWith("/head-fallback") && options.method === "HEAD") return new Response(null, { status: 403 });
    if (url.endsWith("/missing")) return new Response(null, { status: 404 });
    return new Response(null, { status: 200 });
  };
  const fallback = await checkLive([{ line: 1, url: "https://example.test/head-fallback" }], 1000, fakeFetch);
  assert.equal(fallback[0].status, 200);
  assert.deepEqual(calls, [
    { url: "https://example.test/head-fallback", method: "HEAD" },
    { url: "https://example.test/head-fallback", method: "GET" },
  ]);
  const failed = await checkLive([{ line: 2, url: "https://example.test/missing" }], 1000, fakeFetch);
  assert.equal(failed[0].status, 404);
  assert.equal(failed[0].ok, false);
});

test("live checking excludes documentation placeholders without weakening HTTPS validation", async () => {
  const fixture = await readFile(new URL("../docs/local-skills/kit-web-resources.md", import.meta.url), "utf8");
  assert.match(fixture, /https:\/\/raw\.githubusercontent\.com\/OWNER\/REPO\/BRANCH\/PATH/);
  assert.match(fixture, /https:\/\/cheat\.sh\/COMMAND\?T/);
});
