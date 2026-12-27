// Tab stays inside the open dialog, whichever one it is. A dialog that moves the focus by itself
// stops the key before it gets here.

const STOPS = 'a[href], button:not(:disabled), input:not(:disabled):not([type="hidden"]), select:not(:disabled), textarea:not(:disabled), summary, iframe, audio[controls], video[controls], [contenteditable="true"], [tabindex]:not([tabindex="-1"])';

/**
 * Where Tab must go so that it does not leave: an index in the dialog's stops, or -1 to let the
 * browser move by itself. `at` is the focused stop, or -1 when the focus is on none of them;
 * `inside` is whether it is in the dialog at all, such as on the dialog itself.
 */
export function wrapTo(at, count, backwards, inside) {
  if (count === 0) return -1;
  if (at < 0) return inside && !backwards ? -1 : backwards ? count - 1 : 0;
  if (backwards) return at === 0 ? count - 1 : -1;
  return at === count - 1 ? 0 : -1;
}

/** Handles one key press for the whole page. */
export function keepTabInDialog(event) {
  if (event.key !== "Tab" || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
  const focused = document.activeElement;
  const open = [...document.querySelectorAll('[aria-modal="true"]')].filter((dialog) => dialog.getClientRects().length > 0);
  const dialog = focused?.closest('[aria-modal="true"]') ?? open[open.length - 1];
  if (!dialog) return;
  const stops = [...dialog.querySelectorAll(STOPS)].filter((stop) => stop.getClientRects().length > 0);
  const next = wrapTo(stops.indexOf(focused), stops.length, event.shiftKey, dialog.contains(focused));
  if (next >= 0) {
    event.preventDefault();
    stops[next].focus();
  } else if (!stops.length) event.preventDefault();
}
