import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("local council power also controls the matching Ask chip", () => {
  assert.match(app, /const localOfflineIds = members\.filter\(isLocalOffline\)/);
  assert.match(app, /composerTargetIds\([\s\S]*localOfflineIds,[\s\S]*\);/);
  assert.match(app, /localOffline \? " chip-local-off"/);
  assert.match(app, /checked=\{targets\.includes\(a\.id\) && !localOffline\} disabled=\{localOffline\}/);
  assert.match(css, /\.chip\.chip-local-off \{[^}]*cursor:\s*not-allowed;/);
});

test("automatically removed local chips return only after their model turns on", () => {
  const effect = app.slice(app.indexOf("const autoLocalOff"), app.indexOf("// The AI chips above the chat box"));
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
