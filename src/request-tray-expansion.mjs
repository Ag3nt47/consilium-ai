// The waiting-request tray is normally compact while Auto-run is on. Resting a mouse on it or
// moving keyboard focus into it opens it temporarily; the disclosure button makes that opening
// permanent. Keeping this state outside React makes the timers and safety guard deterministic.

/** A passing pointer should not flash the tray open. */
export const REQUEST_TRAY_HOVER_OPEN_MS = 150;
/** Give the pointer time to leave the expanded tray before it closes. */
export const REQUEST_TRAY_HOVER_CLOSE_MS = 280;
/** Ignore pointer clicks on actions while hover expansion is still moving them into place. */
export const REQUEST_TRAY_ACTION_GUARD_MS = 520;

export function requestTrayExpansionState(collapsed) {
  return { open: !collapsed, collapsed, hover: false, focus: false };
}

/**
 * @param {{
 *   collapsed: boolean,
 *   changed(state: ReturnType<typeof requestTrayExpansionState>): void,
 *   later(run: () => void, ms: number): unknown,
 *   cancel(timer: unknown): void,
 *   now(): number,
 * }} host
 */
export function createRequestTrayExpansion({ collapsed: initial, changed, later, cancel, now }) {
  let collapsed = initial;
  let hover = false;
  let focus = false;
  let pointerInside = false;
  let pointerSuppressed = false;
  let opening = null;
  let closing = null;
  let guardUntil = 0;

  const state = () => ({ open: !collapsed || hover || focus, collapsed, hover, focus });
  let shown = state();
  const publish = () => {
    const next = state();
    if (next.open === shown.open && next.collapsed === shown.collapsed
      && next.hover === shown.hover && next.focus === shown.focus) return;
    shown = next;
    changed(next);
  };
  const stopOpening = () => { if (opening !== null) cancel(opening); opening = null; };
  const stopClosing = () => { if (closing !== null) cancel(closing); closing = null; };
  const openFromHover = () => {
    opening = null;
    if (!pointerInside || pointerSuppressed || !collapsed || hover) return;
    hover = true;
    guardUntil = now() + REQUEST_TRAY_ACTION_GUARD_MS;
    publish();
  };
  const closeHover = () => {
    closing = null;
    if (pointerInside || !hover) return;
    hover = false;
    publish();
  };

  return {
    snapshot: state,
    /** Follow Auto-run when its setting changes. */
    reset(nextCollapsed) {
      stopOpening();
      stopClosing();
      collapsed = nextCollapsed;
      hover = false;
      focus = false;
      pointerInside = false;
      pointerSuppressed = false;
      guardUntil = 0;
      publish();
    },
    /** Called only for real mouse movement, not layout-generated boundary events. */
    move(inside) {
      const movedAfterSuppression = inside && pointerSuppressed;
      if (inside === pointerInside && !movedAfterSuppression) return;
      pointerInside = inside;
      if (inside) {
        pointerSuppressed = false;
        stopClosing();
        if (collapsed && !hover && !focus && opening === null) {
          opening = later(openFromHover, REQUEST_TRAY_HOVER_OPEN_MS);
        }
      } else {
        stopOpening();
        if (hover && closing === null) closing = later(closeHover, REQUEST_TRAY_HOVER_CLOSE_MS);
      }
    },
    /** Focus moving between descendants keeps the tray open; leaving it releases focus-open. */
    focus(inside) {
      if (inside === focus) return;
      focus = inside;
      if (inside) {
        stopOpening();
        stopClosing();
      } else {
        // It was already open while focused, so a resting pointer keeps it open without another
        // wait. If focus cancelled a pending close after the pointer left, finish that close now.
        hover = pointerInside && collapsed;
      }
      publish();
    },
    /** A click pins a temporary opening; the next click explicitly collapses it. */
    toggle() {
      stopOpening();
      stopClosing();
      const temporary = collapsed && (hover || focus);
      collapsed = temporary ? false : !collapsed;
      hover = false;
      focus = false;
      if (collapsed) guardUntil = 0;
      // An explicit collapse wins until the pointer actually moves again.
      pointerSuppressed = collapsed && pointerInside;
      publish();
    },
    /** Only pointer clicks are passed here; keyboard activation remains available. */
    blocksAction() {
      return now() < guardUntil;
    },
    stop() {
      stopOpening();
      stopClosing();
    },
  };
}
