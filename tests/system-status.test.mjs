import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("PC pressure and Wi-Fi share one System Status box", () => {
  assert.match(app, /<SystemStatusBox pressure=\{pressure\} wifi=\{wifi\} names=\{agentNames\} \/>/);
  assert.match(css, /\.sidebar \.system-status > :is\(\.pc-pressure, \.wifi-strength\)/);
  for (const theme of ["glass", "netrunner", "retro84"]) {
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] :is\\([^)]*\\.system-status`), theme);
  }
});

test("AI chips above the chat box are always shown and decide who answers", () => {
  assert.doesNotMatch(app, /\{prefs\.showComposerTools && \(\s*<>\s*<span className="section-label">Ask<\/span>/);
  assert.match(app, /const composerTargets = \(\) => composerTargetIds\(\s*members\.map\(\(member\) => member\.id\),\s*targets,\s*true,/);
});

test("the whole System Status box is one hover and click target", () => {
  const box = app.slice(app.indexOf("function SystemStatusBox"), app.indexOf("// The prompt box keeps its own text"));
  assert.match(box, /<button\s+ref=\{trigger\}\s+type="button"\s+className="system-status"/);
  assert.match(box, /System Status<\/div>[\s\S]*className="pc-pressure"[\s\S]*<WifiStrengthBar wifi=\{wifi\} \/>\s*<\/button>/,
    "PC pressure and Wi-Fi rows both sit inside the one button");
  assert.doesNotMatch(box, /<button[^>]*className="pc-pressure"/, "PC pressure is no longer a separate button");
  assert.match(css, /\.system-status:hover \{/);
  assert.match(css, /:is\(\.btn, \.chip, \.pv-tab, \.task-pill, \.conv, \.system-status, textarea/, "hover glow covers the whole box");
});

test("closing the System Status dialog restores focus to its trigger", () => {
  const box = app.slice(app.indexOf("function SystemStatusBox"), app.indexOf("// The prompt box keeps its own text"));
  assert.match(box, /setOpen\(false\);\s*trigger\.current\?\.focus\(\)/);
  assert.match(box, /e\.key === "Escape"\) close\(\)/);
  assert.match(box, /onClick=\{close\} autoFocus>Close/);
});

test("clicking System Status shows PC pressure and Wi-Fi details together", () => {
  const box = app.slice(app.indexOf("function SystemStatusBox"), app.indexOf("// The prompt box keeps its own text"));
  assert.match(box, /meter\("CPU"[\s\S]*meter\("Memory"[\s\S]*>Wi-Fi<\/div>\s*<WifiDetail wifi=\{wifi\} \/>/);
  const wifi = app.slice(app.indexOf("function WifiDetail"), app.indexOf("function SystemStatusBox"));
  for (const field of ["Link quality", "Status", "Signal", "Link rate"]) assert.match(wifi, new RegExp(field));
});
