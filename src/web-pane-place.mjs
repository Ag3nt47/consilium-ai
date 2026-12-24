/** Checked points per side. A menu or dialog narrower than the gap between them could be missed. */
const POINTS = 9;

/**
 * Where a web pane's page may be drawn, or null when it must be hidden.
 *
 * The page is a view of the operating system laid over Consilium's own page, so it would cover any
 * menu or dialog that opens above it. It is therefore shown only while the pane's place is wholly
 * in view with nothing of Consilium's in front of it.
 *
 * @param {{ left: number, top: number, width: number, height: number }} rect
 * @param {{ width: number, height: number }} viewport
 * @param {(x: number, y: number) => boolean} uncovered whether the pane is the top thing at a point
 */
export function webPanePlace(rect, viewport, uncovered) {
  if (rect.width < 40 || rect.height < 40) return null;
  if (rect.left < -1 || rect.top < -1 || rect.left + rect.width > viewport.width + 1 || rect.top + rect.height > viewport.height + 1) return null;
  for (let row = 0; row < POINTS; row += 1) {
    for (let column = 0; column < POINTS; column += 1) {
      const x = rect.left + 3 + ((rect.width - 6) * column) / (POINTS - 1);
      const y = rect.top + 3 + ((rect.height - 6) * row) / (POINTS - 1);
      if (!uncovered(x, y)) return null;
    }
  }
  return {
    x: Math.round(rect.left),
    y: Math.round(rect.top),
    width: Math.round(rect.width),
    height: Math.round(rect.height),
    viewport: viewport.width,
  };
}

/**
 * What a pane says about something its page did.
 *
 * @param {string} kind
 * @param {string} detail an address, a file name or the reason, depending on the kind
 */
export function webPaneNotice(kind, detail) {
  const short = detail.length > 200 ? `${detail.slice(0, 200)}…` : detail;
  switch (kind) {
    case "download": return `Downloading ${short}. Choose where to save it.`;
    case "saved": return `Saved to ${short}`;
    case "download-cancelled": return `Download cancelled: ${short}`;
    case "download-failed": return `Not downloaded. ${short}`;
    default: return `Consilium blocked an address this page tried to open: ${short}`;
  }
}
