// The Auto-run warning opens out of its button the way the project chooser's boxes open out of
// theirs: a line rises from the button's right edge and opens leftwards into the box. This works
// out where the box sits so that its right edge is above the button's, and where the short
// connecting line goes.

const BOX_WIDTH = 540;
const EDGE = 16;
/** The gap between the button and the box, which the connecting line bridges. */
const GAP = 9;

/**
 * @param anchor the button's right edge and top, in viewport pixels
 * @param viewport the window's inner width and height
 * @returns distances for the box: `right` and `bottom` from the window's edges, `maxHeight` that
 *   keeps it on screen, and `link`, the connecting line's distance from the box's right edge, or
 *   null when the box had to move so far that the line would not meet it.
 */
export function autoRunBoxPlace(anchor, viewport) {
  const width = Math.max(0, Math.min(BOX_WIDTH, viewport.width - EDGE * 2));
  const wanted = viewport.width - anchor.right;
  // Never off the left or the right of the window.
  const right = Math.round(Math.max(EDGE, Math.min(wanted, viewport.width - EDGE - width)));
  const bottom = Math.round(Math.max(EDGE, viewport.height - anchor.top + GAP));
  const offset = Math.round(wanted - right);
  return {
    right,
    bottom,
    maxHeight: Math.max(160, Math.round(viewport.height - bottom - EDGE)),
    link: offset >= 0 && offset <= width - 4 ? offset : null,
  };
}
