import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(`../${relative}`, import.meta.url), "utf8");

test("whole-model placement UI supports explained automatic and manual choices", () => {
  const component = read("src/LocalModelFit.tsx");

  assert.match(component, /planWholeModelPlacement/);
  assert.match(component, /compatibleModelHosts/);
  assert.match(component, /option value="auto">Automatic/);
  assert.match(component, /option value="manual">Manual/);
  assert.match(component, /capability\.agent === entry\.id && capability\.model === entry\.model/);
  assert.match(component, /Consilium never falls back to another host silently/);
  assert.match(component, /const hostId = placement\.hostId === "local" \? null : placement\.hostId/);
  assert.match(component, /api\.setLocalModelHost\(entry\.id, hostId\)/);
});

test("placement APIs expose only bounded model identity and host metadata", () => {
  const backend = read("src-tauri/src/customai.rs");
  const commands = read("src-tauri/src/lib.rs");
  const api = read("src/api.ts");

  const safeStruct = backend.match(/pub struct LocalModel \{[\s\S]*?^\}/m)?.[0] ?? "";
  assert.match(safeStruct, /pub id: String/);
  assert.match(safeStruct, /pub model: String/);
  assert.match(safeStruct, /pub runner: String/);
  assert.match(safeStruct, /pub host: Option<String>/);
  assert.doesNotMatch(safeStruct, /base_url|key|endpoint/);
  assert.match(commands, /fn get_local_models\(/);
  assert.match(commands, /fn set_local_model_host\(/);
  assert.match(api, /localModels: \(\) => invoke<LocalModelConfig\[]>\("get_local_models"\)/);
  assert.match(api, /setLocalModelHost: \(id: string, host: string \| null\)/);
});
