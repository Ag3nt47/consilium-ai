import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { expireReconnectStatus, shouldAnnounceReconnect } from "../src/reconnect-status.ts";

const app = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const api = readFileSync(new URL("../src/api.ts", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

test("reconnect reports device, syncing, completion and retry failure states", () => {
  assert.match(api, /consilium:\/\/reconnect-sync/);
  assert.match(app, /Device reconnected/);
  assert.match(app, /Syncing…/);
  assert.match(app, /Waiting to reconnect/);
  assert.match(app, /Sync complete/);
  assert.match(app, /Sync failed/);
  assert.match(app, /status\.phase === "slow" \? "Still syncing…"/, "slow is not called a failure");
  assert.match(app, /else if \(status\.phase === "failed"\) \{\s*showReconnectToast\(status\.detail, 6500\)/);
  assert.match(app, /status\.phase === "complete" \|\| status\.phase === "waiting"/);
  assert.match(app, /Notification\.permission === "granted"/);
});

test("a peer that flaps or sends a duplicate reconnect does not keep producing notifications", () => {
  const seen = new Map();
  assert.equal(shouldAnnounceReconnect(seen, "mac", 0), true);
  assert.equal(shouldAnnounceReconnect(seen, "mac", 0), false);
  assert.equal(shouldAnnounceReconnect(seen, "windows", 1), true);
  assert.equal(shouldAnnounceReconnect(seen, "mac", 59_990), false);
  assert.equal(shouldAnnounceReconnect(seen, "mac", 119_980), false);
  assert.equal(shouldAnnounceReconnect(seen, "mac", 179_980), true);
});

test("an older badge timer cannot erase a later status, even with the same phase", () => {
  const waiting = { node: "mac", peer: "Mac", phase: "waiting", detail: "Disconnected" };
  const syncing = { ...waiting, phase: "syncing", detail: "Syncing" };
  const newerWaiting = { ...waiting };
  const other = { ...waiting, node: "windows", peer: "Windows" };

  assert.deepEqual(expireReconnectStatus({ mac: waiting, windows: other }, waiting), { windows: other });
  const live = { mac: syncing };
  assert.equal(expireReconnectStatus(live, waiting), live);
  const newer = { mac: newerWaiting };
  assert.equal(expireReconnectStatus(newer, waiting), newer);
});

test("the reconnect status follows each visual identity and reduced motion", () => {
  assert.match(css, /\[data-theme="glass"\] \.reconnect-sync[\s\S]*backdrop-filter:\s*blur/);
  assert.match(css, /\[data-theme="netrunner"\] \.reconnect-sync[\s\S]*text-transform:\s*uppercase/);
  assert.match(css, /\[data-theme="retro84"\] \.reconnect-sync[\s\S]*#ff2a85/);
  assert.match(css, /prefers-reduced-motion:[\s\S]*\.reconnect-sync-syncing/);
});
