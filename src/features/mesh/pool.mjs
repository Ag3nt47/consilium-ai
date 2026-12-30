// How a model's weights would fit on the graphics cards of linked computers. Pure arithmetic: it
// reads what each computer reported and starts nothing.

/** Kept free on each card for the runner's own buffers and the conversation, in MiB. */
export const CARD_RESERVE = 1024;

/** Every card whose free memory its driver told, largest usable first. */
export function usableCards(computers) {
  return computers.flatMap(({ id, name, cards }) => (cards ?? []).map((card, index) => ({ computer: id, computerName: name, index, card: card.name, free: card.free_mb })))
    .filter((card) => Number.isFinite(card.free) && card.free > CARD_RESERVE)
    .map(({ free, ...card }) => ({ ...card, usable: free - CARD_RESERVE }))
    .sort((a, b) => b.usable - a.usable || a.computer.localeCompare(b.computer) || a.index - b.index);
}

/**
 * The smallest arrangement that holds the weights: one card, else the cards of one computer, else
 * cards of several. The fewest computers win, for every link between them costs time on each word.
 */
export function poolFit(computers, weightsMb) {
  const cards = usableCards(computers);
  const total = cards.reduce((sum, card) => sum + card.usable, 0);
  const unknown = computers.filter(({ cards: list }) => list === null || (list ?? []).some((card) => !Number.isFinite(card.free_mb))).map(({ name }) => name);
  if (!(weightsMb > 0)) return { kind: "ask", total, unknown, parts: [] };
  const one = cards.filter((card) => card.usable >= weightsMb).at(-1);
  if (one) return { kind: "card", total, unknown, parts: [{ ...one, share: weightsMb }] };
  const groups = Map.groupBy ? [...Map.groupBy(cards, (card) => card.computer).values()]
    : [...cards.reduce((map, card) => map.set(card.computer, [...(map.get(card.computer) ?? []), card]), new Map()).values()];
  const room = (list) => list.reduce((sum, card) => sum + card.usable, 0);
  groups.sort((a, b) => room(b) - room(a) || a[0].computer.localeCompare(b[0].computer));
  const whole = groups.filter((list) => room(list) >= weightsMb).at(-1);
  if (whole) return { kind: "computer", total, unknown, parts: shares(whole, weightsMb) };
  if (total < weightsMb) return { kind: "none", total, unknown, missing: weightsMb - total, parts: [] };
  const used = [];
  for (const list of groups) { if (room(used) >= weightsMb) break; used.push(...list); }
  return { kind: "split", total, unknown, parts: shares(used, weightsMb) };
}

/** Each card's part of the weights, in proportion to what it can hold. The parts add up exactly. */
function shares(cards, weightsMb) {
  const room = cards.reduce((sum, card) => sum + card.usable, 0);
  let before = 0, placed = 0;
  return cards.map((card) => {
    before += card.usable;
    const upTo = Math.round((weightsMb * before) / room), share = upTo - placed;
    placed = upTo;
    return { ...card, share };
  });
}
