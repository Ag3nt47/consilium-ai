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
  const [catalog, settings] = await Promise.all([
    read("src-tauri/src/toolbox.rs"),
    read("src/tools.tsx"),
  ]);

  assert.match(catalog, /name: "Strata Local AI"/);
  assert.match(catalog, /https:\/\/github\.com\/Niko1221\/Strata\/releases\/latest/);
  assert.match(catalog, /detect: "strata"/);
  assert.match(settings, /openUrl\(tool\.source\)/);
  assert.match(settings, /"Open download"/);
});
