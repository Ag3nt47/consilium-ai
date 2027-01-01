/** Pure state transitions for the Add your own AI Settings form. */
export function nextServiceSelection(previous, address, local, presetOverride = null) {
  const changed = previous.url !== address || previous.local !== local;
  return {
    url: address,
    local,
    preset: typeof presetOverride === "number" ? presetOverride : changed ? -1 : previous.preset,
    changed,
  };
}

/** A probe result may update the form only while it belongs to the current endpoint. */
export function scanIsCurrent(scan, currentScan) {
  return scan === currentScan;
}
