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

/**
 * Observes `element` and its direct children for layout changes.
 *
 * ResizeObserver notifications are deferred and deduplicated to the next
 * animation frame so updating `minBlockSize` on the slot does not mutate an
 * observed parent synchronously inside a child's resize delivery.
 */
export function observeExplainabilitySlot(element, apply, observers = globalThis) {
  const { ResizeObserver: Sizes, MutationObserver: Changes } = observers;
  if (typeof Sizes !== "function") return () => {};
  const view = element.ownerDocument?.defaultView ?? globalThis;
  const raf =
    observers.requestAnimationFrame ??
    (typeof view.requestAnimationFrame === "function"
      ? view.requestAnimationFrame.bind(view)
      : (cb) => setTimeout(cb, 0));
  const cancelRaf =
    observers.cancelAnimationFrame ??
    (typeof view.cancelAnimationFrame === "function"
      ? view.cancelAnimationFrame.bind(view)
      : clearTimeout);

  let frame = 0;
  const cancel = () => {
    if (!frame) return;
    cancelRaf(frame);
    frame = 0;
  };
  const schedule = () => {
    if (frame) return;
    frame = raf(() => {
      frame = 0;
      if (element.isConnected !== false) apply();
    });
  };

  const ro = new Sizes(schedule);
  ro.observe(element);
  for (const child of Array.from(element.children ?? [])) ro.observe(child);

  let mo;
  if (typeof Changes === "function") {
    mo = new Changes((records) => {
      for (const record of records) {
        for (const node of record.addedNodes ?? []) {
          if (node?.nodeType === 1) ro.observe(node);
        }
        for (const node of record.removedNodes ?? []) {
          if (node?.nodeType === 1) ro.unobserve(node);
        }
      }
      cancel();
      apply();
    });
    mo.observe(element, { childList: true });
  }

  return () => {
    ro.disconnect();
    mo?.disconnect();
    cancel();
  };
}
