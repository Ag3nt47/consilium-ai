import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const backend = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
const engine = readFileSync(new URL("../src-tauri/src/engine.rs", import.meta.url), "utf8");

test("the request tray starts minimized and follows auto-run", () => {
  assert.match(app, /const \[collapsed, setCollapsed\] = useState\(autoRun\);/);
  assert.match(app, /useEffect\(\(\) => setCollapsed\(autoRun\), \[autoRun\]\);/);
  assert.match(app, /autoRun=\{!!council\?\.auto_run_commands \|\| chatAutoRun\}/);
});

test("resting the mouse on the folded tray opens it, and its buttons wait until it has settled", () => {
  const tray = app.slice(app.indexOf("function RequestTray("), app.indexOf("function agentState("));
  assert.match(tray, /const open = !collapsed \|\| peek;/);
  assert.match(tray, /onPointerEnter=\{enter\} onPointerLeave=\{leave\}/);
  assert.match(tray, /event\.pointerType === "touch"\) return;/);
  assert.match(tray, /inert=\{!collapsed \|\| \(peek && armed\) \? undefined : true\}/);
  assert.match(tray, /contains\(document\.activeElement\)\) setPeek\(false\)/, "typing an answer keeps it open");
  assert.match(tray, /document\.documentElement\.addEventListener\("mouseleave", leaveWindow\)/,
    "leaving the app closes a hover-open tray when it does not contain focus");
  assert.match(tray, /window\.addEventListener\("blur", leaveWindow\)/);
  assert.match(tray, /if \(!over\.current && !inner\.current\?\.contains\(document\.activeElement\)\) setPeek\(false\);/,
    "replacing a focused request reconciles focus even when its control unmounts without blur");
  assert.match(tray, /\}, \[item\?\.key\]\);/);
  const ms = (name) => Number(app.match(new RegExp(`const ${name} = (\\d+);`))[1]);
  assert.ok(ms("TRAY_ARM_MS") > 280, "longer than the 280ms opening movement in styles.css");
});

test("the tray waits for a chat's auto-run setting so it never flashes open", () => {
  assert.match(app, /\.finally\(\(\) => \{ if \(live\) setChatAutoRunFor\(current\); \}\)/);
  assert.match(app, /pendingItems\.length > 0 && \(council\?\.auto_run_commands \|\| chatAutoRunFor === current\) && \(/);
});

test("each chat gets its own tray, so a manual expand doesn't carry into the next auto-run chat", () => {
  assert.match(app, /<RequestTray\n\s+key=\{current \?\? ""\}/);
});

test("the tray leaves out boxes auto-run is running but keeps ones the human started", () => {
  assert.match(app, /pollCommandKeys\(conversation,\s*api\.runningCommands,/);
  assert.match(app, /if \(cmd\.has\(key\) && !hiddenFromTray\(key, backendRunning, runningCommands\)\) found\.push/);
  assert.match(app, /running: busyCommands,/);
});

test("the same editor handles pending local shell boxes in chat and the tray", () => {
  assert.match(app, /event\.sender !== "human" && event\.sender !== "consilium" && !event\.via && fence\.closed && runsOn\(fence\.lang, OS\)/);
  assert.match(app, /!running && canEditCommand\(event, fence\)[\s\S]*?actions\.edit\(event\.id, index, fence,/);
  assert.match(app, /!running && !commands\.handled\.has\(item\.key\) && canEditCommand\(item\.event, item\.fence\)[\s\S]*?commands\.edit\(item\.event\.id, item\.index, item\.fence,/);
  assert.match(app, /api\.runCommand\(current, eventId, index\)/);
  assert.match(app, /api\.runEditedCommand\(\s*activeCommandEdit\.conversation, activeCommandEdit\.eventId, activeCommandEdit\.index, code,/);
});

test("a linked AI's box runs here only through the native review", () => {
  assert.match(app, /!!event\.via && fence\.closed && runsOn\(fence\.lang, OS\)/);
  assert.match(app, /canRunLinked\(event, fence\) \? \([\s\S]*?actions\.runLinked\(event\.id, index\)/);
  assert.match(app, /api\.runLinkedCommand\(current, eventId, index\)/);
  const linked = backend.match(/async fn run_linked_command\([\s\S]*?\n}/)?.[0] ?? "";
  const review = linked.indexOf("confirm_pages(");
  assert.ok(review > 0 && review < linked.indexOf("recheck_linked_command(") && review < linked.indexOf("run_claimed_block("));
  assert.equal(backend.match(/take_linked_command\(/g)?.length, 1, "nothing else may claim a linked box");
});

test("auto-continue notes never mark human-only, install, or elevation requests as approved in the UI", () => {
  assert.match(app, /function requiresHumanApproval\(request: string\): boolean/);
  assert.match(app, /\^\\s\*\\\[HUMAN_ONLY\\\]/);
  assert.match(app, /if \(!request \|\| requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /if \(e\.seq <= afterSeq && !structured && !requiresHumanApproval\(request\)\) continue;/);
  assert.doesNotMatch(app, /if \(autoApproves && !requiresHumanApproval\(request\)\) continue;/);
  assert.match(app, /Auto-approval pending/);
  assert.match(app, /Awaiting approval on \$\{peer\}/);
});

test("an auto-run chat rechecks a newly visible local ordinary request", () => {
  assert.match(app, /const autoApproves = chatAutoRun;/, "turning off recurring rounds does not pause ordinary approvals");
  assert.match(app, /const autoApprovalWakeKey = useMemo\(/);
  assert.match(app, /localAutoApprovalSignature\(events, unanswered, autoApproves, offHere,\s*members\.filter\(\(member\) => showReviewStatus \|\| !member\.local_model\)\.map/);
  assert.match(app, /if \(event\.sender === "human" \|\| event\.via \|\| off\.includes\(event\.sender\)\) continue;/);
  assert.match(app, /autoApprovalWoken\.current\.get\(current\)\?\.signature === autoApprovalWakeKey\) return;/,
    "revisiting a chat must not ask again for the same requests");
  assert.match(backend, /state\.engine\.schedule_auto_run_recheck\(&conversation\)/);
  assert.match(engine, /fn can_recheck_auto_run\(&self, conv: &str\)[\s\S]*?crate::auto_run::is_on\(self\.store\.dir\(\), conv\)/);
  const recheck = engine.match(/fn can_recheck_auto_run\(&self, conv: &str\)[\s\S]*?\n    }/)?.[0];
  assert.ok(recheck && !recheck.includes("is_mirror"), "local requests in a linked mirror also deserve a recovery check");
  assert.match(app, /pending\.has\(key\) && !requiresHumanApproval\(request\)/);
  assert.match(app, /\[current, chatAutoRunFor, autoApproves, autoApprovalWakeKey\]/);
  assert.match(app, /api\.recheckChatAutoRun\(current\)/);
  assert.match(api, /recheckChatAutoRun: \(conversation: string\) => invoke<void>\("recheck_chat_auto_run"/);
  assert.match(backend, /fn recheck_chat_auto_run\(state: State<AppState>, conversation: String\)/);
  assert.match(backend, /chat_auto_run,\s+recheck_chat_auto_run,\s+switched_off,/);
});

function compileAutoApprovalEffect() {
  const wakeState = app.slice(app.indexOf("const autoApprovalWoken = useRef"));
  const effect = wakeState.match(/useEffect\(\(\) => \{[\s\S]*?\}, \[current, chatAutoRunFor, autoApproves, autoApprovalWakeKey\]\);/)?.[0];
  assert.ok(effect);
  return new Function(
    "useEffect", "current", "chatAutoRunFor", "autoApproves", "autoApprovalWakeKey", "autoApprovalWoken", "api", "setError", effect,
  );
}

test("a failed Auto-run recheck can retry on revisit without clearing a newer wake", async () => {
  const applyEffect = compileAutoApprovalEffect();
  const cache = { current: new Map() };
  const errors = [];
  const calls = [];
  const bridge = {
    recheckChatAutoRun(chat) {
      return new Promise((resolve, reject) => calls.push({ chat, resolve, reject }));
    },
  };
  const visit = (key, on = true, loadedFor = "sample-chat") =>
    applyEffect((run) => run(), "sample-chat", loadedFor, on, key, cache, bridge, (error) => errors.push(error));

  visit("first-request");
  visit("first-request");
  assert.equal(calls.length, 1);
  calls[0].reject(new Error("temporary bridge failure"));
  await Promise.resolve();
  visit("first-request");
  assert.equal(calls.length, 2);
  assert.match(errors[0], /temporary bridge failure/);

  visit("second-request");
  assert.equal(calls.length, 3);
  calls[1].reject(new Error("stale bridge failure"));
  calls[2].resolve();
  await Promise.resolve();
  visit("second-request");
  assert.equal(calls.length, 3);
  assert.equal(errors.length, 1);
  assert.ok(calls.every(({ chat }) => chat === "sample-chat"));

  visit("third-request", true, "another-chat");
  assert.equal(calls.length, 3, "a chat waits for its own setting before waking approvals");
  visit("third-request");
  visit("", false);
  visit("third-request");
  assert.equal(calls.length, 5, "enabling again permits a new wake of the same still-pending request");
  calls[3].reject(new Error("stale wake from before Auto-run was disabled"));
  calls[4].resolve();
  await Promise.resolve();
  visit("third-request");
  assert.equal(calls.length, 5);
  assert.equal(errors.length, 1);
});

test("a browser-preview chat can recheck a pending request without a native bridge", async () => {
  const originalLocation = Object.getOwnPropertyDescriptor(globalThis, "location");
  Object.defineProperty(globalThis, "location", { configurable: true, value: { search: "" } });
  try {
    const { demoApi } = await import("../src/demo.ts");
    const bridge = { ...demoApi };
    const cache = { current: new Map() };
    const errors = [];
    const applyEffect = compileAutoApprovalEffect();
    const visit = () => applyEffect((run) => run(), "sample-chat", "sample-chat", true, "pending-request:0", cache, bridge, (error) => errors.push(error));

    visit();
    await Promise.resolve();
    visit();
    assert.equal(cache.current.get("sample-chat")?.signature, "pending-request:0");
    assert.deepEqual(errors, []);
  } finally {
    if (originalLocation) Object.defineProperty(globalThis, "location", originalLocation);
    else delete globalThis.location;
  }
});
