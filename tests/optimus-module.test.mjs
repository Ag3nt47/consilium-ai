import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const manifest = JSON.parse(readFileSync(new URL("../examples/modules/optimus/module.json", import.meta.url), "utf8"));
const schema = JSON.parse(readFileSync(new URL("../docs/module.schema.json", import.meta.url), "utf8"));

test("Optimus connector exposes bounded controls and saved-approved updates", () => {
  assert.equal(manifest.id, "optimus");
  assert.deepEqual(manifest.connector, { adapter: "optimus" });
  const actions = Object.fromEntries(manifest.actions.map((action) => [action.id, action]));
  assert.deepEqual(Object.keys(actions), ["inspect-status", "open", "safe-stop", "run-approved-updates"]);
  assert.match(actions["inspect-status"].prompt, /read-only checks only/);
  assert.match(actions.open.prompt, /Do not install Optimus, guess a path, change settings, start maintenance/);
  assert.match(actions["safe-stop"].prompt, /--safe-stop/);
  assert.match(actions["safe-stop"].prompt, /Never force-kill/);
  assert.match(actions["run-approved-updates"].prompt, /--continue-updates/);
  assert.match(actions["run-approved-updates"].prompt, /already approved in Optimus/);
  assert.match(actions["run-approved-updates"].prompt, /must not enable a scope, save preferences, run cleanup or debloat/);
  assert.match(actions["run-approved-updates"].prompt, /ordinary permissions and exact approval request/);
});

test("Optimus manifest cannot supply executable or process authority", () => {
  const text = JSON.stringify(manifest);
  assert.equal("executable" in manifest.connector, false);
  assert.equal("command" in manifest.connector, false);
  assert.equal("arguments" in manifest.connector, false);
  assert.match(text, /Never force-kill Optimus or an installer/i);
  assert.deepEqual(schema.$defs.connector.properties.adapter.enum, ["angerona", "jarvis", "optimus"]);
  assert.equal(schema.$defs.connector.additionalProperties, false);
});
