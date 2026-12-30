// Which cards stand in the dock: a list of names, never the cards themselves. What a card shows is
// read from its conversation each time, so the dock always has the newest version.

export const MOST = 12;
const ID = /^[A-Za-z0-9._:-]{1,80}$/;
export const keyOf = (card) => `${card.conversation} ${card.id}`;

/** What was saved, without anything that is not a card or is there twice. */
export function readDock(text) {
  let list;
  try { list = JSON.parse(text ?? "[]"); } catch { return []; }
  if (!Array.isArray(list)) return [];
  const seen = new Set();
  return list.filter((card) => {
    const good = card && [card.conversation, card.id].every((part) => typeof part === "string" && ID.test(part)) && !seen.has(keyOf(card));
    if (good) seen.add(keyOf(card));
    return good;
  }).slice(0, MOST).map(({ conversation, id, folded }) => ({ conversation, id, folded: folded === true }));
}

/** Puts a card on top, or takes it out when it is there. A full dock says so by answering null. */
export function toggled(dock, card) {
  if (dock.some((one) => keyOf(one) === keyOf(card))) return dock.filter((one) => keyOf(one) !== keyOf(card));
  return dock.length >= MOST ? null : [{ conversation: card.conversation, id: card.id, folded: false }, ...dock];
}

/** One place up (-1) or down (1). */
export function moved(dock, key, by) {
  const at = dock.findIndex((card) => keyOf(card) === key), to = at + by;
  if (at < 0 || to < 0 || to >= dock.length) return dock;
  const next = [...dock];
  [next[at], next[to]] = [next[to], next[at]];
  return next;
}

export const folded = (dock, key) => dock.map((card) => (keyOf(card) === key ? { ...card, folded: !card.folded } : card));
