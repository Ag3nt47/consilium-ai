import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { builtinModuleReleaseUrl } from "../src/module-launch.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const manifest = JSON.parse(read("../examples/modules/angerona-mini-scanner/module.json"));
const schema = JSON.parse(read("../docs/module.schema.json"));

test("Mini Scanner is a first-party Module with a read-only status workflow", () => {
  assert.equal(manifest.id, "angerona-mini-scanner");
  assert.deepEqual(manifest.connector, { adapter: manifest.id });
  assert.ok(schema.$defs.connector.properties.adapter.enum.includes(manifest.id));
  assert.deepEqual(manifest.actions.map(({ id }) => id), ["inspect-status"]);
  assert.match(manifest.actions[0].prompt, /read-only/);
  const capability = JSON.parse(read("../src-tauri/capabilities/default.json"));
  assert.doesNotMatch(manifest.actions[0].prompt, /github|official releases/i);
  assert.equal(builtinModuleReleaseUrl(manifest.id, []), null);
  assert.equal(builtinModuleReleaseUrl(manifest.id, ["Alice/Angerona-Mini-Scanner"]),
    "https://github.com/Alice/Angerona-Mini-Scanner/releases/latest");
  assert.ok(capability.permissions.some((permission) =>
    permission.allow?.some(({ url }) => url === "https://github.com/*/*/releases*")));
  assert.doesNotMatch(JSON.stringify(capability), /\/(?:Angerona-Mini-Scanner|Optimus)\/releases/i);
  assert.match(read("../src-tauri/src/module_connectors.rs"), /supported_controls: vec!\["inspect-status"\.into\(\)\]/);
});

test("Retirement removes Zero Breach launch and Settings entry points", () => {
  const backend = read("../src-tauri/src/lib.rs");
  const toolbox = read("../src-tauri/src/toolbox.rs");
  const app = read("../src/App.tsx");
  assert.doesNotMatch(backend, /security_scan/);
  assert.doesNotMatch(toolbox, /name:\s*"Zero Breach Toolkit"/);
  assert.doesNotMatch(app, /SecurityScanSettings/);
});


test("the built-in Optimus card uses the existing adapter for read-only status", () => {
  const optimus = JSON.parse(read("../src-tauri/builtin-modules/optimus-status.json"));
  assert.equal(optimus.id, "optimus-status");
  assert.deepEqual(optimus.connector, { adapter: "optimus" });
  assert.deepEqual(optimus.actions.map(({ id }) => id), ["inspect-status"]);
  assert.match(optimus.actions[0].prompt, /read-only/);
  assert.doesNotMatch(optimus.actions[0].prompt, /github|official releases/i);
  assert.equal(builtinModuleReleaseUrl(optimus.id, []), null);
  assert.equal(builtinModuleReleaseUrl(optimus.id, ["Bob/Optimus"]), "https://github.com/Bob/Optimus/releases/latest");
});
