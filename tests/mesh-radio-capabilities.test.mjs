import test from "node:test";
import assert from "node:assert/strict";
import {
  formatRadioLine,
  formatRadioPower,
  formatRecoveryOutcome,
  formatRecoverySupport,
  summarizeMeshCapabilities,
} from "../src/radio-capabilities.mjs";

test("radio power, support, and outcome formatters cover all states", () => {
  assert.equal(formatRadioPower("on"), "On");
  assert.equal(formatRadioPower("off"), "Off");
  assert.equal(formatRadioPower("unavailable"), "Unavailable");
  assert.equal(formatRadioPower("unknown"), "Unknown");

  assert.equal(formatRecoverySupport("automatic"), "Automatic");
  assert.equal(formatRecoverySupport("manual_only"), "Manual only");
  assert.equal(formatRecoverySupport("unsupported"), "Unsupported");

  assert.equal(formatRecoveryOutcome("idle"), "Idle");
  assert.equal(formatRecoveryOutcome("recovered"), "Recovered");
  assert.equal(formatRecoveryOutcome("already_on"), "Already on");
  assert.equal(formatRecoveryOutcome("failed"), "Failed");
  assert.equal(formatRecoveryOutcome("capped"), "Paused (retry cap reached)");
  assert.equal(formatRecoveryOutcome("cancelled"), "Cancelled");
});

test("formatRadioLine distinguishes Bluetooth app-disabled state from radio-off state", () => {
  assert.equal(
    formatRadioLine("Bluetooth", {
      kind: "bluetooth",
      power_state: "unknown",
      auto_recovery: "manual_only",
      enabled_in_app: false,
      detail: "Bluetooth is off in Consilium.",
    }),
    "Bluetooth: Off in Consilium (Manual only)",
  );

  assert.equal(
    formatRadioLine("Bluetooth", {
      kind: "bluetooth",
      power_state: "unavailable",
      auto_recovery: "unsupported",
      enabled_in_app: false,
      detail: "Native Bluetooth is available on Windows and macOS.",
    }),
    "Bluetooth: Unavailable (Unsupported)",
  );
});

test("summarizeMeshCapabilities highlights paused recovery caps and handles missing reports", () => {
  assert.equal(summarizeMeshCapabilities(null), "Waiting for capability report");

  const healthy = {
    os: "macos",
    wifi: {
      kind: "wifi",
      power_state: "on",
      auto_recovery: "automatic",
      enabled_in_app: true,
      detail: "Wi-Fi connected",
    },
    bluetooth: {
      kind: "bluetooth",
      power_state: "on",
      auto_recovery: "manual_only",
      enabled_in_app: true,
      detail: "Bluetooth ready",
    },
    recovery: {
      attempts_in_window: 0,
      max_attempts: 3,
      cooldown_secs: 30,
      cooldown_remaining_ms: 0,
      capped: false,
      last_attempt_ms: null,
      last_outcome: "idle",
      last_error: null,
    },
    updated_at: 100,
  };
  assert.equal(
    summarizeMeshCapabilities(healthy),
    "Wi-Fi: On (Automatic) · Bluetooth: On (Manual only)",
  );

  const capped = {
    ...healthy,
    recovery: {
      ...healthy.recovery,
      attempts_in_window: 3,
      capped: true,
      last_outcome: "capped",
    },
  };
  assert.equal(
    summarizeMeshCapabilities(capped),
    "Wi-Fi: On (Automatic) · Bluetooth: On (Manual only) · Recovery paused (3/3)",
  );
});
