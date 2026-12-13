import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");

test("GlassOS uses spatial glass surfaces, pill controls and tabular telemetry", () => {
  assert.match(css, /--radius:\s*18px;/);
  assert.match(css, /--muted:\s*#94a3b8;/i);
  assert.match(css, /\[data-theme="glass"\] :is\(\.sidebar,[\s\S]*backdrop-filter:\s*blur\(24px\) saturate\(145%\)/);
  assert.match(css, /\[data-theme="glass"\] :is\(\.chip,[\s\S]*border-radius:\s*999px;/);
  assert.match(css, /\[data-theme="glass"\] :is\(\.brand-version,[\s\S]*font-variant-numeric:\s*tabular-nums;/);
  // Council cards glow on hover but never lift: a translated glass card inside the clipping
  // council list was torn by WebKit (cut off on the right and below the pointer).
  assert.match(css, /\[data-theme="glass"\] \.sidebar \.agent:hover[^{]*\{[^}]*box-shadow/);
  assert.doesNotMatch(css, /\.agent:hover[^{]*\{[^}]*transform:\s*translate/);
  assert.match(css, /\.sidebar \.agent-list \{ padding: 4px; margin: -4px; \}/);
});

test("Netrunner uses chamfered HUD panels, micro tags and segmented telemetry", () => {
  assert.match(css, /--bg:\s*#090b0e;/i);
  assert.match(css, /--accent:\s*#00f0ff;/i);
  assert.match(css, /clip-path:\s*polygon\(0 0, calc\(100% - var\(--hud-cut\)\)/);
  assert.match(css, /content:\s*"\[" attr\(data-hud-node\) "\]";/);
  assert.match(css, /repeating-linear-gradient\(90deg, transparent 0 10px, #090b0e 10px 13px\)/);
  assert.match(css, /\.agent-working \.agent-state::after[\s\S]*0xA1/);
  assert.match(app, /data-hud-node=\{agent\.id\.toUpperCase\(\)\}/);
  assert.match(app, /className=\{`msg from-\$\{e\.sender\}`\} data-hud-node=\{e\.sender\.toUpperCase\(\)\}/);
});

test("Retro 84 uses synthwave framing and semantic arcade colors", () => {
  assert.match(css, /--bg:\s*#1a0b2e;/i);
  assert.match(css, /--accent:\s*#ff2a85;/i);
  assert.match(css, /--c-human:\s*#00f5d4;[\s\S]*--c-gpt:\s*#8b5cf6;/i);
  assert.match(css, /--task-done:\s*#00f5d4;/i);
  assert.match(css, /--task-blocked:\s*#ffd166;/i);
  assert.match(css, /\[data-theme="retro84"\] \.main::before[\s\S]*perspective\(420px\) rotateX\(58deg\)/);
  assert.match(css, /\[data-theme="retro84"\] \.command-box[\s\S]*border-color:\s*#00f5d4;/);
  assert.match(css, /\[data-theme="retro84"\] \.persona-chips \.chip[\s\S]*color:\s*#ffd166;/);
  assert.match(css, /\[data-theme="retro84"\] \.agent-name[\s\S]*letter-spacing:\s*0;/);
});

test("theme identities remain local and reduced-motion aware", () => {
  assert.doesNotMatch(css, /@import\s+url/i);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)[\s\S]*\[data-theme="netrunner"\] \.agent-working \.dot-working::after/);
  assert.match(app, /name:\s*"GlassOS"/);
  assert.match(app, /name:\s*"Netrunner"[\s\S]*Tactical cyberdeck HUD/);
  assert.match(app, /name:\s*"Retro '84"[\s\S]*Synthwave CRT/);
});

test("GlassOS applies accent hover glow across left-sidebar boxes", () => {
  assert.match(
    css,
    /\[data-theme="glass"\] \.sidebar :is\(\.system-status, \.conv, \.chat-select-btn, \.btn, \.btn\.primary, \.btn\.on, \.task-summary, \.task-item, \.task-current\):hover:not\(:disabled\)[\s\S]*box-shadow:[\s\S]*0 0 12px color-mix/,
  );
  assert.match(css, /\[data-theme="glass"\] \.chat-select-panel \.conv:hover/);
  assert.match(css, /\[data-theme="glass"\] \.sidebar \.conversations,[\s\S]*padding:\s*4px;\s*margin:\s*-4px;/);
});
