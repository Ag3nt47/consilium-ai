import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { describeCommand } from "../src/live-progress.mjs";

const css = readFileSync(new URL("../src/live-progress.css", import.meta.url), "utf8").replace(/\r\n/g, "\n");

test("the live-progress box has its own look in every theme", () => {
  for (const theme of ["glass", "netrunner", "retro84"]) {
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] \\.live-progress \\{`), `${theme} surface`);
    assert.match(css, new RegExp(`\\[data-theme="${theme}"\\] \\.live-progress-track`), `${theme} meter`);
  }
});

test("the themed opening line plays only with effects on and never under reduced motion", () => {
  const rule = css.indexOf("animation: live-progress-line-down");
  assert.ok(rule > 0);
  const guard = css.lastIndexOf("@media (prefers-reduced-motion: no-preference)", rule);
  const selector = css.lastIndexOf('[data-effects="on"]:is([data-theme="netrunner"], [data-theme="retro84"]) .live-progress {', rule);
  assert.ok(guard > 0 && selector > guard, "the animation sits inside the motion guard, behind the effects switch");
  assert.equal(css.slice(guard, rule).split("@media").length, 2, "no other media block opens in between");
});

test("the box stays readable over chat text: no theme gives it a see-through surface", () => {
  const alphas = [...css.matchAll(/\[data-theme="(\w+)"\] \.live-progress \{[^}]*?\n {4}rgba\([^)]*?, ([\d.]+)\);/g)];
  assert.equal(alphas.length, 3);
  for (const [, theme, alpha] of alphas) assert.ok(Number(alpha) >= 0.8, `${theme} surface is ${alpha}`);
});

test("a command box is titled by its first real command, not by a line that stores a value", () => {
  const powershell = "$w = 'C:\\Agent47-build\\consilium-5031'\n$env:CARGO_TARGET_DIR = \"F:\\target\"\ngit -C $w status --short";
  assert.equal(describeCommand(powershell).title, "git -C $w status --short");
  assert.equal(describeCommand('S="D:/scratch pad"\nlog=$S/out.txt\nnpm test').title, "npm test");
  assert.equal(describeCommand("$ok = $true; $n = 3; Get-ChildItem").title, "Get-ChildItem");
});

test("a line that stores what a program printed still names the work", () => {
  assert.equal(describeCommand("$out = cargo test --locked --lib").title, "$out = cargo test --locked --lib");
  assert.equal(describeCommand("$sha = git rev-parse HEAD").title, "$sha = git rev-parse HEAD");
  assert.equal(describeCommand("NODE_ENV=test npm run build").title, "NODE_ENV=test npm run build");
  assert.equal(describeCommand("$w = 'only this'").title, "Command");
});
