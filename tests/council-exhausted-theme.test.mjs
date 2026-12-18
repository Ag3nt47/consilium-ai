import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("the Council card uses the same computed quota state for its class and label", () => {
  assert.match(app, /const exhausted = isExhausted\(agent\);/);
  assert.match(app, /\$\{exhausted \? " agent-exhausted" : ""\}/);
  assert.match(app, /\{exhausted && \(\s*<em className="agent-exhausted-tag"/);
});

test("quota exhaustion has a shared red card treatment in every built-in theme", () => {
  for (const theme of ["GlassOS", "Netrunner", "Retro '84"]) {
    assert.match(app, new RegExp(`name:\\s*${JSON.stringify(theme).replaceAll("'", "\\'")}`));
  }

  assert.match(
    css,
    /\.agent\.agent-exhausted:not\(\.agent-local-off\)\s*\{[^}]*--agent-exhausted-border:\s*#ff7575;[^}]*--agent-exhausted-text:\s*#ffc1c1;[^}]*border-color:\s*var\(--agent-exhausted-border\);[^}]*background-color:\s*#40191f;/s,
  );
  assert.match(css, /\[data-theme="glass"\] \.sidebar \.agent:hover[^{]*\{[^}]*var\(--agent-exhausted-border,/s);
  assert.match(css, /--hud-top-line:\s*var\(--agent-exhausted-border,[^;]+;[^}]*--hud-bottom-line:\s*var\(--agent-exhausted-border,/s);
  assert.match(css, /border-top:\s*1px solid var\(--agent-exhausted-border,[^)]+\)\);[^}]*border-bottom:\s*1px solid var\(--agent-exhausted-border,/s);
});

test("a refreshed quota removes the red surface without a stale color transition", () => {
  assert.match(css, /\.agent \{ transition: box-shadow 0\.15s ease; \}/);
  assert.doesNotMatch(css, /\.agent \{ transition:[^}]*\b(?:border-color|background)\b/);
  assert.match(css, /\[data-theme="glass"\] \.agent \{[^}]*transition:\s*box-shadow 220ms ease;/s);
});
