// What every window of the kit does with the keyboard: it takes the focus when it opens, keeps it
// while it is open, and gives it back when it closes.
import { useEffect, useRef, type RefObject } from "react";

/** `hold` is false for a panel beside the window, which must not pull the focus out of the rest. */
export function useHeldFocus<Element extends HTMLElement>(panel: RefObject<Element | null>, hold = true) {
  const before = useRef<HTMLElement | null>(null);
  useEffect(() => {
    before.current = document.activeElement as HTMLElement | null;
    const first = panel.current?.querySelector<HTMLElement>("[data-autofocus]");
    (first ?? panel.current)?.focus({ preventScroll: true });
    return () => { if (before.current?.isConnected) before.current.focus({ preventScroll: true }); };
  }, [panel]);
  // When the control that had the focus is taken away (a row that was answered), take it back.
  useEffect(() => { if (hold && document.activeElement === document.body) panel.current?.focus({ preventScroll: true }); });
}

/** Where a window is drawn: over the whole of Consilium, never clipped by what opened it. */
export const overWindow = () => document.querySelector(".app") ?? document.body;
