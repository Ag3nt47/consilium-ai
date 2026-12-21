/** Wi-Fi bar colour: red below 25%, green above 75%, through orange and yellow in between. */
export function wifiColor(percent) {
  const pct = Math.min(100, Math.max(0, Number(percent) || 0));
  const hue = pct <= 25 ? 0 : pct >= 75 ? 120 : Math.round(((pct - 25) / 50) * 120);
  return `hsl(${hue}, 85%, 50%)`;
}

/** Short word for the bar: Poor < 25 ≤ Fair < 50 ≤ Good < 75 ≤ Excellent. */
export function wifiLabel(percent) {
  const pct = Number(percent) || 0;
  return pct < 25 ? "Poor" : pct < 50 ? "Fair" : pct < 75 ? "Good" : "Excellent";
}

/** Tooltip text explaining what the percentage is based on. */
export function wifiDetail(status) {
  if (!status || !status.connected) return status?.recovery_detail || "Wi-Fi is off or not connected";
  const parts = [`Wi-Fi link quality ${status.percent}% (signal strength)`];
  if (typeof status.rssi_dbm === "number") parts.push(`signal ${status.rssi_dbm} dBm`);
  if (typeof status.link_mbps === "number") parts.push(`link ${Math.round(status.link_mbps)} Mbps`);
  return parts.join(" · ");
}
