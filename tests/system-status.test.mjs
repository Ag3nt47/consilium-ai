import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("PC pressure and Wi-Fi share one System Status box", () => {
  assert.match(app, /className="system-status"[\s\S]{0,200}System Status<\/div>\s*<ResourcePressureGauge[^>]*\/>\s*<WifiStrengthBar wifi=\{wifi\} \/>/);
  assert.match(css, /\.sidebar \.system-status > :is\(\.pc-pressure, \.wifi-strength\)/);
  for (const theme of ["glass", "netrunner", "retro84"]) {
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] :is\\([^)]*\\.system-status`), theme);
  }
});

test("AI chips above the chat box are always shown and decide who answers", () => {
  assert.doesNotMatch(app, /\{prefs\.showComposerTools && \(\s*<>\s*<span className="section-label">Ask<\/span>/);
  assert.match(app, /const composerTargets = \(\) => composerTargetIds\(\s*members\.map\(\(member\) => member\.id\),\s*targets,\s*true,/);
});
