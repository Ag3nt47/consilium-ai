/**
 * Reads a conversation from its end. `first` gets the newest part as soon as it is there, `rest`
 * everything older, once, when all of it has been read. Whatever goes wrong with a part, the whole
 * conversation is read instead, so that a part is never missing without a word.
 *
 * @returns once everything was handed over, or nothing more is wanted (`wanted` said no).
 */
export async function openInParts({ readPart, readAll, first, rest, wanted, pause = () => new Promise((resolve) => setTimeout(resolve, 0)) }) {
  let page;
  try { page = await readPart(null); } catch {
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
      page = await readPart(page.earlier);
      parts.push(page.events);
    }
  } catch {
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
