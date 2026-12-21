export function formatRadioPower(state) {
  switch (state) {
    case "on":
      return "On";
    case "off":
      return "Off";
    case "unavailable":
      return "Unavailable";
    default:
      return "Unknown";
  }
}

export function formatRecoverySupport(support) {
  switch (support) {
    case "automatic":
      return "Automatic";
    case "manual_only":
      return "Manual only";
    default:
      return "Unsupported";
  }
}

export function formatRecoveryOutcome(outcome) {
  switch (outcome) {
    case "recovered":
      return "Recovered";
    case "already_on":
      return "Already on";
    case "failed":
      return "Failed";
    case "capped":
      return "Paused (retry cap reached)";
    case "cancelled":
      return "Cancelled";
    default:
      return "Idle";
  }
}

export function formatRadioLine(label, capability) {
  if (!capability) return `${label}: Unknown`;
  if (label === "Bluetooth" && !capability.enabled_in_app && capability.auto_recovery !== "unsupported") {
    return `${label}: Off in Consilium (${formatRecoverySupport(capability.auto_recovery)})`;
  }
  return `${label}: ${formatRadioPower(capability.power_state)} (${formatRecoverySupport(capability.auto_recovery)})`;
}

export function summarizeMeshCapabilities(capabilities) {
  if (!capabilities) return "Waiting for capability report";
  const wifi = formatRadioLine("Wi-Fi", capabilities.wifi);
  const bt = formatRadioLine("Bluetooth", capabilities.bluetooth);
  const recovery = capabilities.recovery;
  if (recovery?.capped) {
    return `${wifi} · ${bt} · Recovery paused (${recovery.attempts_in_window}/${recovery.max_attempts})`;
  }
  return `${wifi} · ${bt}`;
}
