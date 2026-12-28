import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const box = app.slice(app.indexOf("function SystemStatusBox"), app.indexOf("// The prompt box keeps its own text"));

test("PC pressure and Wi-Fi share one System Status box", () => {
  assert.match(app, /<SystemStatusBox pressure=\{pressure\} wifi=\{wifi\} names=\{agentNames\} linkStatus=\{linkStatus\} \/>/);
  assert.match(css, /\.sidebar \.system-status > :is\(\.pc-pressure, \.wifi-strength\)/);
  for (const theme of ["glass", "netrunner", "retro84"]) {
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] :is\\([^)]*\\.system-status`), theme);
  }
});

test("AI chips above the chat box are always shown and decide who answers", () => {
  assert.doesNotMatch(app, /\{prefs\.showComposerTools && \(\s*<>\s*<span className="section-label">Ask<\/span>/);
  assert.match(app, /const composerTargets = \(\) => \{\s*const memberIds = members\.map\(\(member\) => member\.id\);\s*return \{\s*to: composerTargetIds\(\s*memberIds,\s*targets,\s*true,/);
  assert.match(app, /useLocalFallback: isFullCouncilSelection\(memberIds, targets, autoOff\.current, autoLocalOff\.current\)/);
});

test("the whole System Status box is one hover and click target", () => {
  assert.match(box, /<button\s+ref=\{trigger\}\s+type="button"\s+className="system-status"/);
  assert.match(box, /System Status<\/div>[\s\S]*className="pc-pressure"[\s\S]*<WifiStrengthBar wifi=\{wifi\} \/>\s*<\/button>/,
    "PC pressure and Wi-Fi rows both sit inside the one button");
  assert.doesNotMatch(box, /<button[^>]*className="pc-pressure"/, "PC pressure is no longer a separate button");
  assert.match(css, /\.system-status:hover \{/);
  assert.match(css, /:is\(\.btn, \.chip, \.pv-tab, \.task-pill, \.conv, \.system-status, textarea/, "hover glow covers the whole box");
  assert.match(css, /^\.sidebar \.system-status\[data-active="true"\],/m,
    "the expanded glow overrides theme frame styles while reading the details");
});

test("pointer hover opens a scrollable readout without opening the dialog or moving focus", () => {
  const preview = box.slice(box.indexOf("{!open && preview && createPortal("), box.indexOf("{open && createPortal("));
  assert.match(box, /onPointerEnter=\{\(event\) => \{\s*if \(event\.pointerType !== "mouse" \|\| open\) return;\s*keepPreview\(\);[\s\S]*?enterTimer\.current = window\.setTimeout\(positionPreview, HOVER_OPEN_DELAY_MS\);/);
  assert.match(box, /onPointerLeave=\{\(event\) => \{[\s\S]*?if \(event\.pointerType === "mouse"\) leavePreview\(\);/,
    "leaving the card always starts the close timer, even before React re-renders");
  assert.match(box, /aria-expanded=\{open\}/, "hover preview is not announced as an expanded dialog");
  assert.match(box, /data-active=\{open \|\| previewOpen \? "true" : undefined\}/);
  assert.match(preview, /role="region"[\s\S]*onPointerEnter=\{keepPreview\}[\s\S]*onPointerLeave=\{leavePreview\}/);
  assert.doesNotMatch(preview, /aria-modal|autoFocus|modal-backdrop/);
  assert.match(css, /\.folder-panel\.system-status-preview \{[^}]*overflow-y: auto/);
});

test("the readout uses the space above or below when neither side fits", () => {
  assert.match(box, /const beside = fitsRight \|\| fitsLeft;/);
  assert.match(box, /beside \? rect\.top : rect\.bottom \+ gap/);
  assert.match(box, /beside \? rect\.bottom : rect\.top - gap/);
  assert.match(box, /const verticalAnchor = top <= bottom \? \{ top \} : \{ bottom \}/);
});

test("closing the System Status dialog restores focus to its trigger", () => {
  assert.match(box, /setOpen\(false\);\s*trigger\.current\?\.focus\(\)/);
  assert.match(box, /e\.key !== "Escape"\) return;\s*if \(open\) close\(\);\s*else hidePreview\(\)/);
  assert.match(box, /onClick=\{\(\) => \{ hidePreview\(\); setOpen\(true\); \}\}/);
  assert.match(box, /onClick=\{close\} autoFocus>Close/);
});

test("System Status shows PC pressure, Wi-Fi and Ethernet together in both views", () => {
  assert.match(box, /meter\("CPU"[\s\S]*meter\("Memory"[\s\S]*>Wi-Fi<\/div>\s*<WifiDetail wifi=\{wifi\} \/>\s*<div className="section-label">Ethernet<\/div>\s*<EthernetDetail ethernet=\{wifi\?\.ethernet\} recoveryDetail=\{wifi\?\.ethernet_recovery_detail\} \/>/);
  assert.equal(box.match(/\{details\}/g)?.length, 2);
  const wifi = app.slice(app.indexOf("function WifiDetail"), app.indexOf("function EthernetDetail"));
  for (const field of ["Link quality", "Status", "Signal", "Link rate"]) assert.match(wifi, new RegExp(field));
  assert.doesNotMatch(wifi, /a wired connection may still be in use/);
});

test("Ethernet status distinguishes missing telemetry from a measured disconnect", () => {
  const ethernet = app.slice(app.indexOf("function EthernetDetail"), app.indexOf("function SystemStatusBox"));
  assert.match(ethernet, /if \(!ethernet\) return.*isn’t available/);
  assert.match(ethernet, /if \(!ethernet\.connected\) return.*recoveryDetail.*Ethernet isn’t connected/);
  assert.match(ethernet, /<dt>Status<\/dt><dd>Connected<\/dd>/);
  assert.match(ethernet, /<dt>Link rate<\/dt>.*Number\.isFinite\(rate\).*"not reported"/);
});

test("Windows Ethernet recovery is explicit, removable and does not expose a command", () => {
  const control = app.slice(app.indexOf("function EthernetRecoveryControl"), app.indexOf("function EthernetDetail"));
  assert.match(control, /api\.ethernetRecoveryStatus\(\)/);
  assert.match(control, /canRemove = status\.installed \|\| status\.needs_cleanup[\s\S]*api\.ethernetRecoveryRemove\(\)[\s\S]*api\.ethernetRecoveryInstall\(adapterId\)/);
  assert.match(control, /catch \(reason\) \{[^}]*api\.ethernetRecoveryStatus\(\)\.then\(setStatus/);
  assert.match(control, /Allow automatic recovery once/);
  assert.match(control, /Remove automatic recovery/);
  assert.match(control, /Clean up incomplete recovery/);
  assert.match(control, /Choose an adapter/);
  assert.match(control, /disabled=\{busy \|\| \(!canRemove && !canInstall\)\}/);
  assert.match(control, /administrator permission to enable the selected adapter/);
  assert.doesNotMatch(control, /command|adapterName|target/);
});
