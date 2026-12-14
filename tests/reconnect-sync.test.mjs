import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("reconnect reports device, syncing, completion and retry failure states", () => {
  assert.match(api, /consilium:\/\/reconnect-sync/);
  assert.match(app, /Device reconnected/);
  assert.match(app, /Syncing…/);
  assert.match(app, /Sync complete/);
  assert.match(app, /Sync failed/);
  assert.match(app, /Notification\.permission === "granted"/);
});

test("the reconnect status follows each visual identity and reduced motion", () => {
  assert.match(css, /\[data-theme="glass"\] \.reconnect-sync[\s\S]*backdrop-filter:\s*blur/);
  assert.match(css, /\[data-theme="netrunner"\] \.reconnect-sync[\s\S]*text-transform:\s*uppercase/);
  assert.match(css, /\[data-theme="retro84"\] \.reconnect-sync[\s\S]*#ff2a85/);
  assert.match(css, /prefers-reduced-motion:[\s\S]*\.reconnect-sync-syncing/);
});
