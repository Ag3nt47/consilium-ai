/**
 * Reads a conversation from its end. `first` gets the newest part as soon as it is there, `rest`
 * everything older, once, when all of it has been read. Whatever goes wrong with a part, the whole
 * conversation is read instead, so that a part is never missing without a word.
 *
 * @returns once everything was handed over, or nothing more is wanted (`wanted` said no).
 */
export async function openInParts({ readPart, readAll, first, rest, wanted, pause = () => new Promise((resolve) => setTimeout(resolve, 0)) }) {
  // A native cursor is the starting byte offset of this part. Demo cursors count messages.
  // Both must make strict progress even when every event in a page was deleted.
  const read = async (before) => {
    const page = await readPart(before);
    const next = page?.earlier;
    if (!Array.isArray(page?.events) || (next !== null && (
      !Number.isSafeInteger(next) || next <= 0 || (before !== null && next >= before)
    ))) throw new Error("The conversation page did not advance.");
    return page;
  };
  if (!wanted()) return;
  let page;
  try { page = await read(null); } catch {
    if (!wanted()) return;
    const all = await readAll();
    if (wanted()) first(all);
    return;
  }
  if (!wanted()) return;
  first(page.events);
  const parts = [];
  try {
    while (page.earlier !== null) {
      // The window draws, and answers the person, between two parts.
      await pause();
      if (!wanted()) return;
      page = await read(page.earlier);
      if (!wanted()) return;
      parts.push(page.events);
    }
  } catch {
    if (!wanted()) return;
    // Release previously gathered pages before requesting another full copy.
    parts.length = 0;
    const all = await readAll();
    if (wanted()) rest(all);
    return;
  }
  if (wanted() && parts.length) rest(parts.reverse().flat());
}

/** How many entries stand before the one that stood first until older ones were added. */
export function addedBefore(before, after) {
  if (!before.length) return 0;
  return Math.max(0, after.findIndex((event) => event.id === before[0].id));
}
