// Collapsed boxes in the chat (a finished PowerShell command, its output, a denied command) open
// while the mouse rests on them and close again after it leaves, with the same expanding motion
// as a click. A click keeps the box open.
//
// Everything here is driven by real pointer movement. Opening a box makes the chat taller, and a
// chat that is following its end then scrolls: the box slides out from under a pointer that has
// not moved. Reacting to that (as mouseenter and mouseleave do) would close the box, scroll back
// and open it again, for ever.

/** The mouse has to rest on a collapsed box this long, so sweeping across the chat opens nothing. */
export const HOVER_OPEN_MS = 320;
/** A box opened by hovering closes this long after the mouse has left it. */
export const HOVER_CLOSE_MS = 420;

/**
 * @template Box
 * @param {{
 *   isOpen(box: Box): boolean,
 *   setOpen(box: Box, open: boolean): void,
 *   later(run: () => void, ms: number): unknown,
 *   cancel(timer: unknown): void,
 * }} host
 */
export function createHoverExpand({ isOpen, setOpen, later, cancel }) {
  /** The box under the pointer at its last movement. */
  let under = null;
  /** The one box this controller opened and will close again. */
  let ours = null;
  let opening = null;
  let closing = null;

  const stopOpening = () => { if (opening !== null) cancel(opening); opening = null; };
  const stopClosing = () => { if (closing !== null) cancel(closing); closing = null; };
  const closeOurs = () => {
    stopClosing();
    const box = ours;
    ours = null;
    if (box !== null && isOpen(box)) setOpen(box, false);
  };

  return {
    /** The pointer moved. `box` is the collapsible box under it, or null. */
    move(box) {
      if (box === under) return;
      under = box;
      stopOpening();
      if (ours !== null) {
        if (box === ours) stopClosing();
        else if (closing === null) closing = later(() => { closing = null; closeOurs(); }, HOVER_CLOSE_MS);
      }
      if (box === null || box === ours || isOpen(box)) return;
      opening = later(() => {
        opening = null;
        if (under !== box || isOpen(box)) return;
        // One box at a time: the reader has moved on from the last one.
        closeOurs();
        ours = box;
        setOpen(box, true);
      }, HOVER_OPEN_MS);
    },
    /**
     * The reader clicked the box's heading. Returns true when the click should not toggle the
     * box: it was open only because of the hover, and the click means "keep it open".
     */
    click(box) {
      stopOpening();
      if (box !== ours) return false;
      stopClosing();
      ours = null;
      return isOpen(box);
    },
    stop() {
      stopOpening();
      closeOurs();
      under = null;
    },
  };
}
