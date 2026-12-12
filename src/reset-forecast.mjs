/** Read both current reset announcements and JSON strings saved by older engines. */
export function resetAnnouncement(value, depth = 0) {
  if (typeof value === "string") {
    const text = value.trim();
    if (!text) return null;
    try {
      const decoded = JSON.parse(text);
      return depth < 2 ? resetAnnouncement(decoded, depth + 1) : null;
    } catch {
      // Broken structured data must never become visible API payload text.
      if (/^[{[\"]/.test(text)) return null;
    }
    const chars = Array.from(text.replace(/\s+/gu, " "));
    return chars.length > 280 ? chars.slice(0, 279).join("") + "…" : chars.join("");
  }
  if (value && typeof value === "object" && !Array.isArray(value) && typeof value.summary === "string") {
    return resetAnnouncement(value.summary, depth);
  }
  return null;
}

/**
 * "1 Reset Available" / "3 Resets Available" when the AI's own CLI reports unused usage resets,
 * otherwise null so the reset-chance forecast shows instead.
 */
export function resetsAvailableLabel(usage) {
  const n = usage && Number.isInteger(usage.resets_available) ? usage.resets_available : 0;
  return n > 0 ? `${n} Reset${n === 1 ? "" : "s"} Available` : null;
}
