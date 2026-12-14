import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");

test("the request tray starts minimized and follows auto-run", () => {
  assert.match(app, /const \[collapsed, setCollapsed\] = useState\(autoRun\);/);
  assert.match(app, /useEffect\(\(\) => setCollapsed\(autoRun\), \[autoRun\]\);/);
  assert.match(app, /autoRun=\{!!council\?\.auto_run_commands \|\| chatAutoRun\}/);
});

test("the tray waits for a chat's auto-run setting so it never flashes open", () => {
  assert.match(app, /\.finally\(\(\) => \{ if \(live\) setChatAutoRunFor\(current\); \}\)/);
  assert.match(app, /pendingItems\.length > 0 && \(council\?\.auto_run_commands \|\| chatAutoRunFor === current\) && \(/);
});

test("each chat gets its own tray, so a manual expand doesn't carry into the next auto-run chat", () => {
  assert.match(app, /<RequestTray\n\s+key=\{current \?\? ""\}/);
});

test("the tray leaves out boxes auto-run is running but keeps ones the human started", () => {
  assert.match(app, /api\.runningCommands\(\)/);
  assert.match(app, /if \(cmd\.has\(key\) && !hiddenFromTray\(key, backendRunning, runningCommands\)\) found\.push/);
  assert.match(app, /running: busyCommands,/);
});

test("the same editor handles pending local PowerShell boxes in chat and the tray", () => {
  assert.match(app, /fence\.closed && shellName\(fence\.lang\) === "PowerShell" && runsOn\(fence\.lang, OS\)/);
  assert.match(app, /!running && canEditPowerShell\(fence\)[\s\S]*?actions\.edit\(event\.id, index, fence\.code,/);
  assert.match(app, /!commands\.running\.has\(item\.key\) && !commands\.handled\.has\(item\.key\) && canEditPowerShell\(item\.fence\)[\s\S]*?commands\.edit\(item\.event\.id, item\.index, item\.fence\.code,/);
  assert.match(app, /api\.runCommand\(current, eventId, index\)/);
  assert.match(app, /api\.runEditedPowerShell\(\s*activeCommandEdit\.conversation, activeCommandEdit\.eventId, activeCommandEdit\.index, code,/);
});

test("auto-continue notes never mark human-only, install, or elevation requests as approved in the UI", () => {
  assert.match(app, /function requiresHumanApproval\(request: string\): boolean/);
  assert.match(app, /\^\\s\*\\\[HUMAN_ONLY\\\]/);
  assert.match(app, /if \(!request \|\| requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /if \(e\.seq <= afterSeq && !requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /if \(autoApproves && !requiresHumanApproval\(request\)\) continue;/);
});
