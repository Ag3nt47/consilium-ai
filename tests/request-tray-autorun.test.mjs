import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const backend = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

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

test("auto-continue notes never mark human-only, install, or elevation requests as approved in the UI", () => {
  assert.match(app, /function requiresHumanApproval\(request: string\): boolean/);
  assert.match(app, /\^\\s\*\\\[HUMAN_ONLY\\\]/);
  assert.match(app, /if \(!request \|\| requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /if \(e\.seq <= afterSeq && !requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /if \(autoApproves && !requiresHumanApproval\(request\)\) continue;/);
});

test("an auto-run chat rechecks a newly visible local ordinary request", () => {
  assert.match(app, /const autoApprovalWakeKey = useMemo\(/);
  assert.match(app, /localAutoApprovalSignature\(events, unanswered, autoApproves, offHere\)/);
  assert.match(app, /if \(event\.sender === "human" \|\| event\.via \|\| off\.includes\(event\.sender\)\) continue;/);
  assert.match(app, /if \(autoApprovalWoken\.current\.get\(current\) === autoApprovalWakeKey\) return;/,
    "revisiting a chat must not ask again for the same requests");
  assert.match(backend, /peer_sync::is_mirror\(&conversation\)\s*\|\| state\.engine\.busy\(&conversation\)/);
  assert.match(app, /pending\.has\(key\) && !requiresHumanApproval\(request\)/);
  assert.match(app, /\[current, autoApprovalWakeKey\]/);
  assert.match(app, /api\.recheckChatAutoRun\(current\)/);
  assert.match(api, /recheckChatAutoRun: \(conversation: string\) => invoke<void>\("recheck_chat_auto_run"/);
  assert.match(backend, /fn recheck_chat_auto_run\(state: State<AppState>, conversation: String\)/);
  assert.match(backend, /chat_auto_run,\s+recheck_chat_auto_run,\s+switched_off,/);
});
