// What every window of the kit does with the keyboard: it takes the focus when it opens, keeps it
// while it is open, and gives it back when it closes.
import { useEffect, useRef, type KeyboardEvent, type RefObject } from "react";

/**
 * The focus goes back to where it was. When that is gone (a command chosen in Ctrl/Cmd+K, whose
 * list closed) and no other window is open, it goes to the message box and not to nothing.
 */
export function giveFocusBack(before: HTMLElement | null) {
  if (before?.isConnected && before !== document.body) before.focus({ preventScroll: true });
  else if (document.activeElement === document.body && !document.querySelector('[aria-modal="true"]')) document.querySelector<HTMLElement>(".composer-row textarea")?.focus({ preventScroll: true });
}

const REACHED = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], summary, [tabindex]:not([tabindex="-1"])';
/** Tab goes round inside the window: what stands behind it is covered, so it cannot be used from here. */
export function keepTab(event: KeyboardEvent<HTMLElement>) {
  if (event.key !== "Tab" || event.defaultPrevented) return;
  const inside = [...event.currentTarget.querySelectorAll<HTMLElement>(REACHED)].filter((one) => one.tabIndex >= 0 && one.getClientRects().length > 0);
  if (!inside.length) { event.preventDefault(); return; }
  const first = inside[0], last = inside[inside.length - 1], at = document.activeElement;
  if (event.shiftKey ? at === first || at === event.currentTarget : at === last) {
    event.preventDefault();
    (event.shiftKey ? last : first).focus();
  }
}

/** `hold` is false for a panel beside the window, which must not pull the focus out of the rest. */
export function useHeldFocus<Element extends HTMLElement>(panel: RefObject<Element | null>, hold = true) {
  const before = useRef<HTMLElement | null>(null);
  useEffect(() => {
    before.current = document.activeElement as HTMLElement | null;
    const first = panel.current?.querySelector<HTMLElement>("[data-autofocus]");
    (first ?? panel.current)?.focus({ preventScroll: true });
    return () => giveFocusBack(before.current);
  }, [panel]);
  // When the control that had the focus is taken away (a row that was answered), take it back.
  useEffect(() => { if (hold && document.activeElement === document.body) panel.current?.focus({ preventScroll: true }); });
}

/** Where a window is drawn: over the whole of Consilium, never clipped by what opened it. */
export const overWindow = () => document.querySelector(".app") ?? document.body;
