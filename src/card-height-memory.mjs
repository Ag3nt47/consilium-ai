// A chat card that is off screen is not drawn (see `.messages > [data-reveal="message"]` in
// styles.css). An undrawn card has no height of its own, so the browser uses the one written
// here: the height the card had the last time it was drawn. Without it the cards above the
// view would change height as they stopped being drawn and the chat would jump.
//
// The browser can remember this by itself (`contain-intrinsic-size: auto`), but it only records
// while the card is one it may skip. A card is never skipped while it arrives, so one that
// scrolled away mid-arrival kept the height it had before it opened and collapsed to a sliver.

const CARDS = ':scope > [data-reveal="message"]';

/** The height to keep for a card whose content box is `blockSize` px tall; null when there is none yet. */
export function heightToRemember(blockSize) {
  if (!Number.isFinite(blockSize) || blockSize <= 0) return null;
  return `${Math.round(blockSize * 100) / 100}px`;
}

/**
 * Records every card's drawn height on the card, for the cards in `list` now and those added
 * later. Returns a function that stops recording.
 */
export function rememberCardHeights(list, observers = globalThis) {
  const { ResizeObserver: Sizes, MutationObserver: Changes } = observers;
  if (typeof Sizes !== "function" || typeof Changes !== "function") return () => {};
  const sizes = new Sizes((entries) => {
    for (const entry of entries) {
      const height = heightToRemember(entry.contentBoxSize?.[0]?.blockSize ?? entry.contentRect?.height);
      if (!height) continue;
      entry.target.style.setProperty("contain-intrinsic-block-size", height);
      entry.target.setAttribute("data-height-known", "true");
    }
  });
  const watched = new WeakSet();
  const watch = () => {
    for (const card of list.querySelectorAll(CARDS)) {
      if (watched.has(card)) continue;
      watched.add(card);
      sizes.observe(card);
    }
  };
  watch();
  const added = new Changes(watch);
  added.observe(list, { childList: true });
  return () => {
    added.disconnect();
    sizes.disconnect();
  };
}
