import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const backend = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const registry = readFileSync(new URL("../src-tauri/src/modules.rs", import.meta.url), "utf8");
const connectors = readFileSync(new URL("../src-tauri/src/module_connectors.rs", import.meta.url), "utf8");
const packages = readFileSync(new URL("../src-tauri/src/module_packages.rs", import.meta.url), "utf8");
const panel = readFileSync(new URL("../src/ModulesPanel.tsx", import.meta.url), "utf8");

test("Modules is a first-class sidebar dialog backed by a registered typed command", () => {
  assert.match(app, />\s*Modules\s*<\/button>/);
  assert.match(app, /<ModulesPanel conversation=\{current\} launch=\{launchModule\}/);
  assert.match(api, /modulesCatalog: \(\) => invoke<ModuleCatalog>\("modules_catalog"\)/);
  assert.match(backend, /modules::modules_catalog,/);
});

test("Modules opens the shared pilot picker without sending a composer message", () => {
  assert.match(panel, /disabled=\{busy\} onClick=\{openHarnesses\}[^>]*>\s*Harness pilots/);
  assert.match(app, /openHarnesses=\{\(\) => \{\s*setShowModules\(false\);\s*setHarnessPanel\(""\);\s*\}\}/);
});

test("module actions use ordinary attachments and council sends, not a manifest process runner", () => {
  assert.match(panel, /api\.attachFiles\(conversation, paths\)/);
  assert.match(app, /api\.send\(current, prompt, to, composerRounds\(\), false, attachments, useLocalFallback\)/);
  assert.doesNotMatch(registry, /std::process::Command|tokio::process::Command/);
  assert.match(registry, /deny_unknown_fields/);
  assert.match(registry, /symlink_metadata/);
  assert.match(connectors, /manifests cannot edit this script/);
  assert.match(connectors, /manifest may select one adapter by its fixed id, but it never supplies an executable/);
});

test("connector status is visible but controls remain council workflows", () => {
  assert.match(api, /interface ModuleConnectorStatus/);
  assert.match(panel, /module\.connector\.supported_updates\.join/);
  assert.match(panel, /moduleLaunchPrompt\(module, action\)/);
  assert.doesNotMatch(api, /moduleConnectorRun|module_connector_run/);
});

test("Angerona dispatch refreshes connector evidence before attachments or council launch", () => {
  const run = panel.slice(panel.indexOf("async function run("), panel.indexOf("return (\n    <div className=\"modal-backdrop\""));
  assert.match(run, /if \(module\.connector\?\.adapter === "angerona"\) \{[\s\S]*?await api\.modulesCatalog\(\)[\s\S]*?refreshedAngeronaAction\(freshCatalog, module, action\)/);
  assert.ok(run.indexOf("refreshedAngeronaAction") < run.indexOf("api.attachFiles"));
  assert.ok(run.indexOf("refreshedAngeronaAction") < run.indexOf("moduleLaunchPrompt"));
});

test("signed module package install, update, remove, and trust store are wired without shells", () => {
  assert.doesNotMatch(packages, /std::process::Command|tokio::process::Command/);
  assert.match(packages, /deny_unknown_fields/);
  assert.match(packages, /symlink_metadata/);
  assert.match(packages, /ED25519/);
  for (const cmd of [
    "module_publishers_list",
    "module_publisher_add",
    "module_publisher_remove",
    "inspect_module_package",
    "install_module_package",
    "remove_module",
  ]) {
    assert.match(backend, new RegExp(`module_packages::${cmd},`));
    assert.match(api, new RegExp(`"${cmd}"`));
  }
  assert.match(panel, /Install package/);
  assert.match(panel, /Trusted publishers/);
  assert.match(panel, /Confirm remove/);
  assert.match(panel, /manifest_sha256: inspection\.manifest_sha256/);
  assert.match(panel, /key_fingerprint: inspection\.key_fingerprint/);
  assert.match(panel, /install_action: inspection\.install_action/);
  assert.match(panel, /existing_version: inspection\.existing_version/);
  assert.match(panel, /existing_publisher_id: inspection\.existing_publisher_id/);
  assert.match(panel, /existing_manifest_sha256: inspection\.existing_manifest_sha256/);
  assert.match(api, /expected: ModulePackageInstallExpectation/);
  assert.match(packages, /InspectedPackageExpectation/);
});
