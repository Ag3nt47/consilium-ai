import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import test from "node:test";
import { runInNewContext } from "node:vm";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const html = readFileSync(new URL("../index.html", import.meta.url), "utf8");
const prefsLoader = app.match(/^function loadPrefs\(\)[\s\S]*?^}/m)?.[0];
assert.ok(prefsLoader);

function load(stored) {
  return runInNewContext(`${stripTypeScriptTypes(prefsLoader)}\nloadPrefs()`, {
    IN_APP: true,
    PREFS_KEY: "consilium.prefs",
    defaultBackdrop: {},
    knownTheme: (theme) => ["netrunner", "glass", "retro84"].includes(theme),
    localStorage: { getItem: () => stored },
  });
}

test("a first installation paints Netrunner before React and keeps it as its default", () => {
  assert.match(html, /<html[^>]*data-theme="netrunner"/);
  assert.equal(load(null).theme, "netrunner");
  assert.equal(load("invalid JSON").theme, "netrunner");
  assert.equal(load(JSON.stringify({ theme: "old-theme" })).theme, "netrunner");
  assert.match(app, /useLayoutEffect\(\(\) => \{\s*document\.documentElement\.dataset\.theme = prefs\.theme/);
});

test("upgrading preserves either supported previously selected theme", () => {
  assert.equal(load(JSON.stringify({ theme: "glass" })).theme, "glass");
  assert.equal(load(JSON.stringify({ theme: "retro84" })).theme, "retro84");
});
