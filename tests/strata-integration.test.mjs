import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");

test("Strata is an optional local council provider with model discovery", async () => {
  const [form, api, backend, commands] = await Promise.all([
    read("src/customai.tsx"),
    read("src/api.ts"),
    read("src-tauri/src/strata.rs"),
    read("src-tauri/src/lib.rs"),
  ]);

  assert.match(form, /Strata \(this computer\)/);
  assert.match(form, /http:\/\/127\.0\.0\.1:8080\/v1/);
  assert.match(form, /Download Strata from the official release/);
  assert.match(form, /api\.probeStrata\(target\)/);
  assert.match(api, /invoke<StrataModel\[]>\("probe_strata"/);
  assert.match(backend, /MAX_MODELS_BODY/);
  assert.match(backend, /\.get\(format!\("\{url\}\/models"\)\)/);
  assert.match(commands, /probe_strata,/);
});

test("Settings exposes the official Strata download without bundling an installer", async () => {
  const [catalog, settings, capability] = await Promise.all([
    read("src-tauri/src/toolbox.rs"),
    read("src/tools.tsx"),
    read("src-tauri/capabilities/default.json"),
  ]);

  assert.match(catalog, /name: "Strata Local AI"/);
  assert.match(catalog, /https:\/\/github\.com\/Niko1221\/Strata\/releases\/latest/);
  assert.match(catalog, /detect: "strata"/);
  assert.match(settings, /openUrl\(tool\.source\)/);
  assert.match(settings, /"Open download"/);
  const sourceUrls = [...catalog.matchAll(/source: "(https:[^"]+)"/g)].map((match) => match[1]);
  const opener = JSON.parse(capability).permissions.find(({ identifier }) => identifier === "opener:allow-open-url");
  assert.ok(opener, "the main window has an opener URL scope");
  const allowedUrls = opener.allow.map(({ url }) => url);
  for (const source of sourceUrls) {
    assert.ok(allowedUrls.includes(source), `${source} is permitted for its catalog button`);
  }
});

test("late Strata scans cannot overwrite a newer provider or manual model edit", async () => {
  const form = await read("src/customai.tsx");
  assert.match(form, /const strataScan = useRef\(0\)/);
  assert.match(form, /const scan = \+\+strataScan\.current/);
  assert.match(form, /if \(!scanIsCurrent\(scan, strataScan\.current\)\) return/);
  const change = form.slice(form.indexOf("function changeService("), form.indexOf("function pick("));
  assert.match(change, /invalidateOllamaScan\(\);[\s\S]*invalidateStrataScan\(\);[\s\S]*setUrl\(next\.url\)/);
  assert.match(change, /if \(next\.changed\) \{\s*setKey\(""\);\s*setOllamaModels\(\[\]\);\s*setStrataModels\(\[\]\);/);
  assert.match(form, /changeService\(e\.target\.value, local\)/);
  assert.match(form, /changeService\(p\.url, p\.local, i\)/);
  assert.match(form, /invalidateStrataScan\(\);\s*setModel\(e\.target\.value\)/);
  assert.match(form, /const scan = \+\+ollamaScan\.current/);
  assert.match(form, /if \(!scanIsCurrent\(scan, ollamaScan\.current\)\) return/);
});
