import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const manifest = JSON.parse(read("../examples/modules/angerona-mini-scanner/module.json"));
const schema = JSON.parse(read("../docs/module.schema.json"));

test("Mini Scanner is a first-party Module with an approved portable open workflow", () => {
  assert.equal(manifest.id, "angerona-mini-scanner");
  assert.deepEqual(manifest.connector, { adapter: manifest.id });
  assert.ok(schema.$defs.connector.properties.adapter.enum.includes(manifest.id));
  assert.deepEqual(manifest.actions.map(({ id }) => id), ["inspect-status", "open"]);
  assert.match(manifest.actions[0].prompt, /read-only/);
  assert.match(manifest.actions[1].prompt, /recheck its SHA-256/);
  assert.match(manifest.actions[1].prompt, /without command-line arguments/);
});

test("Retirement removes Zero Breach launch and Settings entry points", () => {
  const backend = read("../src-tauri/src/lib.rs");
  const toolbox = read("../src-tauri/src/toolbox.rs");
  const app = read("../src/App.tsx");
  assert.doesNotMatch(backend, /security_scan/);
  assert.doesNotMatch(toolbox, /name:\s*"Zero Breach Toolkit"/);
  assert.doesNotMatch(app, /SecurityScanSettings/);
});
