import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");

test("Ask omits powered-off or starting local models and keeps the routing guard", () => {
  const askStart = app.indexOf('<span className="section-label">Ask</span>');
  const askRow = app.slice(askStart, app.indexOf('<span className="spacer" />', askStart));
  assert.match(app, /const askChips = members\.filter\(\(a\) => !isLocalOffline\(a\)\);/);
  assert.match(askRow, /\{askChips\.map\(\(a\) =>/);
  assert.match(askRow, /isExhausted\(a\) \? " chip-exhausted"/);
  assert.match(askRow, /checked=\{targets\.includes\(a\.id\)\} onChange=\{\(\) => toggleTarget\(a\.id\)\}/);
  assert.match(app, /const localOfflineIds = members\.filter\(isLocalOffline\)/);
  assert.match(app, /composerTargetIds\([\s\S]*localOfflineIds,[\s\S]*\);/);
});

test("automatically removed local chips return only after their model turns on", () => {
  const effect = app.slice(app.indexOf("const autoLocalOff"), app.indexOf("const composerTargets"));
  assert.match(effect, /autoLocalOff\.current\.add\(id\)/);
  assert.match(effect, /if \(offline\.has\(id\)\) continue/);
  assert.match(effect, /autoLocalOff\.current\.delete\(id\)/);
  assert.match(effect, /if \(memberIds\.has\(id\)\) restore\.push\(id\)/);
  assert.doesNotMatch(
    effect,
    /setTargets\(\(selected\) => \{[\s\S]*autoLocalOff\.current/,
    "React state updaters must remain pure when StrictMode invokes them twice",
  );
});

test("a powered-off local model shows as off in the council chat switch", () => {
  const start = app.indexOf("const serverOff = isLocalOffline(a);");
  assert.notEqual(start, -1);
  const end = app.indexOf("Model picker for", start);
  assert.notEqual(end, -1);
  const card = app.slice(start, end);
  assert.match(card, /const off = serverOff \|\| offHere\.includes\(a\.id\)/);
  assert.match(card, /disabled=\{!current \|\| serverOff\}\s+onClick=\{\(\) => void toggleOn\(a\.id\)\}/);
  assert.match(card, /serverOff \? "Off in this chat"/);
});
