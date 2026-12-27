import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("LocalAiPreferences exposes automatic backup toggle, RAM reserve, and cloud availability threshold", () => {
  const dialog = read("src/LocalAiPreferences.tsx");
  const app = read("src/App.tsx");
  const api = read("src/api.ts");
  const config = read("src-tauri/src/config.rs");
  const lib = read("src-tauri/src/lib.rs");

  assert.match(dialog, /Automatic backup/);
  assert.match(dialog, /Minimum free RAM to keep/);
  assert.match(dialog, /Cloud availability trigger/);
  assert.match(dialog, /autoBackup:\s*event\.target\.checked/);
  assert.match(dialog, /minFreeRamMb:\s*Number\(event\.target\.value\)/);
  assert.match(dialog, /cloudBelowPercent:\s*Number\(event\.target\.value\)/);

  assert.match(app, /autoBackup=\{autoLocalBackup\}/);
  assert.match(app, /minFreeRamMb=\{localBackupMinFreeRamMb\}/);
  assert.match(app, /cloudBelowPercent=\{localBackupCloudBelowPercent\}/);

  assert.match(api, /auto_local_backup\?:\s*boolean;/);
  assert.match(api, /local_backup_min_free_ram_mb\?:\s*number;/);
  assert.match(api, /local_backup_cloud_below_percent\?:\s*number;/);

  assert.match(config, /pub auto_local_backup:\s*bool/);
  assert.match(config, /pub local_backup_min_free_ram_mb:\s*u64/);
  assert.match(config, /pub local_backup_cloud_below_percent:\s*u8/);
  assert.match(lib, /set_local_ai_backup_preferences\(/);

  const demo = read("src/demo.ts");
  assert.match(demo, /auto_local_backup:\s*true/);
  assert.match(demo, /local_backup_min_free_ram_mb:\s*768/);
  assert.match(demo, /local_backup_cloud_below_percent:\s*0/);
  assert.match(demo, /options\?\.autoBackup !== undefined/);
  assert.match(demo, /options\?\.minFreeRamMb !== undefined/);
  assert.match(demo, /options\?\.cloudBelowPercent !== undefined/);
});
