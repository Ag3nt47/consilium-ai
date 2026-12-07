import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const manifest = JSON.parse(readFileSync(new URL("../examples/modules/angerona/module.json", import.meta.url), "utf8"));
const schema = JSON.parse(readFileSync(new URL("../docs/module.schema.json", import.meta.url), "utf8"));

test("Angerona connector exposes bounded controls and governed update review", () => {
  assert.equal(manifest.id, "angerona");
  assert.deepEqual(manifest.connector, { adapter: "angerona" });
  const actions = Object.fromEntries(manifest.actions.map((action) => [action.id, action]));
  assert.deepEqual(Object.keys(actions), ["inspect-status", "open", "safe-stop", "review-updates"]);
  assert.match(actions["inspect-status"].prompt, /read-only checks only/);
  assert.match(actions.open.prompt, /Do not install or repair Angerona, guess a path/);
  assert.match(actions["safe-stop"].prompt, /STOP or tray-Quit/);
  assert.match(actions["safe-stop"].prompt, /Never kill by process name, force-terminate/);
  assert.match(actions["safe-stop"].prompt, /native retirement/);
  assert.match(actions["review-updates"].prompt, /in-app update review workflow/);
  assert.match(actions["review-updates"].prompt, /Do not approve, download, install, activate, retry/);
  assert.match(actions["review-updates"].prompt, /package, custody, rollback, and activation safeguards/);
});

test("Angerona manifest cannot supply launcher, process, package or update authority", () => {
  const text = JSON.stringify(manifest);
  assert.equal("executable" in manifest.connector, false);
  assert.equal("command" in manifest.connector, false);
  assert.equal("arguments" in manifest.connector, false);
  assert.equal("package" in manifest.connector, false);
  assert.equal("update_url" in manifest.connector, false);
  assert.match(text, /never installs Angerona or accepts launcher paths/i);
  assert.deepEqual(schema.$defs.connector.properties.adapter.enum, ["angerona", "jarvis", "optimus"]);
  assert.equal(schema.$defs.connector.additionalProperties, false);
});
