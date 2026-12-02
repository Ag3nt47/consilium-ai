// Stabilizes the live Explainability slot height during an active turn so fluctuating
// activity text and progress rows do not bounce chat messages up and down.

export const EXPLAINABILITY_BASELINE_HEIGHT = 56;
export const EXPLAINABILITY_SETTLE_MS = 1500;
export const EXPLAINABILITY_WIDTH_TOLERANCE = 4;

/**
 * Creates initial floor-tracking state for `.thinking-slot`.
 */
export function createSlotFloorState() {
  return { floor: 0, width: 0 };
}

/**
 * Advances the monotonic height floor for `.thinking-slot`.
 *
 * While `active` is true, the floor only grows so mid-turn status changes and
 * typed-text restarts never shrink the slot and drop chat messages downward.
 * When the slot width changes significantly (window or sidebar resize), the
 * floor resets to the current natural height so reclaimed horizontal space can
 * reduce vertical height cleanly.
 */
export function nextSlotFloor(state, { active, contentHeight, width }) {
  const cleanWidth = Math.max(0, Math.round(Number(width) || 0));
  const cleanHeight = Math.max(0, Math.ceil(Number(contentHeight) || 0));
  const widthChanged =
    state.width > 0 &&
    cleanWidth > 0 &&
    Math.abs(cleanWidth - state.width) > EXPLAINABILITY_WIDTH_TOLERANCE;
  const baseFloor = widthChanged ? 0 : state.floor;
  const floor = active ? Math.max(baseFloor, cleanHeight) : baseFloor;
  return {
    floor,
    width: cleanWidth || state.width,
  };
}

/**
 * Formats the inline `min-block-size` value for a tracked floor, returning an
 * empty string when the CSS baseline already covers it.
 */
export function slotMinBlockSize(floor) {
  return floor > EXPLAINABILITY_BASELINE_HEIGHT ? `${Math.ceil(floor)}px` : "";
}
