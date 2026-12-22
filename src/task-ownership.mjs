/**
 * Which human message each working AI is answering, and which later ones are waiting for it.
 *
 * A read receipt is written when a message is handed to an AI. A message sent while that AI is
 * still answering an earlier one joins its queue and has no receipt yet, so the newest message
 * is not always the one being worked on.
 */
export function taskOwnership(events, working) {
  const out = new Map();
  if (!working.length) return out;
  const messages = events.filter((event) => event.kind === "message" && event.sender === "human");
  if (!messages.length) return out;
  const seen = new Map(working.map((id) => [id, new Set()]));
  for (const event of events) {
    if (event.kind === "seen") for (const message of event.seen ?? []) seen.get(event.sender)?.add(message);
  }
  const entry = (message) => {
    if (!out.has(message.id)) out.set(message.id, { working: [], queued: [] });
    return out.get(message.id);
  };
  for (const id of working) {
    const addressed = messages.filter((message) => !message.to?.length || message.to.includes(id));
    let current = addressed.findLastIndex((message) => seen.get(id).has(message.id));
    // No receipt yet (the turn is just starting, or the log predates receipts): the newest
    // message is the best answer, as it was before receipts placed this line.
    if (current < 0) {
      entry(addressed.at(-1) ?? messages.at(-1)).working.push(id);
      continue;
    }
    entry(addressed[current]).working.push(id);
    for (const message of addressed.slice(current + 1)) entry(message).queued.push(id);
  }
  return out;
}
