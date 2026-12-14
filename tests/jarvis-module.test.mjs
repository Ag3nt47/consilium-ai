import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const manifest = JSON.parse(readFileSync(new URL("../examples/modules/jarvis/module.json", import.meta.url), "utf8"));
const schema = JSON.parse(readFileSync(new URL("../docs/module.schema.json", import.meta.url), "utf8"));

test("JARVIS connector exposes bounded controls and read-only update review", () => {
  assert.equal(manifest.id, "jarvis");
  assert.deepEqual(manifest.connector, { adapter: "jarvis" });
  const actions = Object.fromEntries(manifest.actions.map((action) => [action.id, action]));
  assert.deepEqual(Object.keys(actions), ["inspect-status", "open", "safe-stop", "review-updates"]);
  assert.match(actions["inspect-status"].prompt, /read-only checks only/);
  assert.match(actions.open.prompt, /Do not install or repair JARVIS, guess a path/);
  assert.match(actions["safe-stop"].prompt, /LocalServer\.stop\(\)/);
  assert.match(actions["safe-stop"].prompt, /Never force-kill by process name/);
  assert.match(actions["review-updates"].prompt, /read-only checks only/);
  assert.match(actions["review-updates"].prompt, /Do not download, pip-install, rebuild/);
  assert.match(actions["review-updates"].prompt, /Consilium install and command approvals/);
});

test("JARVIS manifest cannot supply launcher, process, package or update authority", () => {
  const text = JSON.stringify(manifest);
  assert.equal("executable" in manifest.connector, false);
  assert.equal("command" in manifest.connector, false);
  assert.equal("arguments" in manifest.connector, false);
  assert.equal("package" in manifest.connector, false);
  assert.equal("update_url" in manifest.connector, false);
  assert.match(text, /never installs JARVIS or accepts launcher paths/i);
  assert.deepEqual(schema.$defs.connector.properties.adapter.enum, ["angerona", "jarvis", "optimus"]);
  assert.equal(schema.$defs.connector.additionalProperties, false);
});
