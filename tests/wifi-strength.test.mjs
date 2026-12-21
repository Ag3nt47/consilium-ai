import { test } from "node:test";
import assert from "node:assert/strict";
import { wifiColor, wifiDetail, wifiLabel } from "../src/wifi-strength.mjs";

test("poor Wi-Fi below 25% is red and good Wi-Fi above 75% is green", () => {
  assert.equal(wifiColor(0), "hsl(0, 85%, 50%)");
  assert.equal(wifiColor(20), "hsl(0, 85%, 50%)");
  assert.equal(wifiColor(50), "hsl(60, 85%, 50%)");
  assert.equal(wifiColor(80), "hsl(120, 85%, 50%)");
  assert.equal(wifiColor(150), "hsl(120, 85%, 50%)");
});

test("labels follow the same bands", () => {
  assert.deepEqual([10, 30, 60, 90].map(wifiLabel), ["Poor", "Fair", "Good", "Excellent"]);
});

test("detail explains the figure and handles a disconnected adapter", () => {
  assert.equal(wifiDetail({ connected: false, percent: 0 }), "Wi-Fi is off or not connected");
  assert.equal(wifiDetail({ connected: false, percent: 0, recovery_detail: "Wi-Fi is hardware-blocked." }), "Wi-Fi is hardware-blocked.");
  assert.equal(
    wifiDetail({ connected: true, percent: 92, rssi_dbm: -54, link_mbps: 400 }),
    "Wi-Fi link quality 92% (signal strength) · signal -54 dBm · link 400 Mbps",
  );
});
