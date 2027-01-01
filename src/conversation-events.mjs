// Ids deleted while this window is open; late batches must never show them again.
const deletedIds = new Set();
/** Remember a deleted message so later merges never add it back. */
export function markDeleted(id) { deletedIds.add(id); }
// A snapshot read before a deletion landed may still hold the deleted message.
function withoutDeleted(events) {
  if (!deletedIds.size) return events;
  return events.some((event) => deletedIds.has(event.id))
    ? events.filter((event) => !deletedIds.has(event.id))
    : events;
}

/** Merge a bounded repair page while retaining events received during a snapshot read. */
export function mergeConversationEvents(events, incoming) {
  events = withoutDeleted(events);
  if (!incoming.length) return events;
  // A small live/recovery batch may meet a snapshot with tens of thousands of entries.
  // Only its IDs can overlap. Avoid a map entry and a temporary pair per stored message.
  const positions = new Map();
  const sparse = incoming.length * 2 < events.length;
  if (sparse) for (const event of incoming) positions.set(event.id, undefined);
  for (let i = 0; i < events.length; i++) {
    const id = events[i].id;
    if (!sparse || positions.has(id)) positions.set(id, i);
  }
  let result = events;
  let inserted = false;
  for (const event of incoming) {
    if (deletedIds.has(event.id)) continue;
    const index = positions.get(event.id);
    if (index === undefined) {
      if (result === events) result = events.slice();
      positions.set(event.id, result.length);
      result.push(event);
      inserted = true;
    } else if (event.attachments?.length) {
      const updated = mergeConversationEvent([result[index]], event)[0];
      if (updated !== result[index]) {
        if (result === events) result = events.slice();
        result[index] = updated;
      }
    }
  }
  return inserted ? orderConversationEvents(result) : result;
}

function sourceKey(event) {
  const source = event.source_event ?? "";
  return source.slice(source.lastIndexOf("/") + 1) || event.id;
}

const journalTime = (event) => Number.isFinite(event.ts) && event.ts > 0 ? event.ts : 0;
const bySequence = (left, right) => (left.seq ?? 0) - (right.seq ?? 0);

function byTime(left, right) {
  const time = journalTime(left) - journalTime(right);
  if (time) return time;
  const leftKey = sourceKey(left);
  const rightKey = sourceKey(right);
  if (leftKey !== rightKey) return leftKey < rightKey ? -1 : 1;
  return bySequence(left, right);
}

/** Keep the browser's live and catch-up merges in the same order as the stored transcript. */
export function orderConversationEvents(events) {
  if (events.every(journalTime)) return events.slice().sort(byTime);

  // A zero time belongs to its nearest timestamped predecessor in journal sequence. Assign
  // anchor and run positions before sorting, so every comparison uses the same total order.
  let anchor = null;
  let run = 0;
  const ranked = events.slice().sort(bySequence).map((event) => {
    if (journalTime(event)) {
      anchor = event;
      run = 0;
    } else {
      run += 1;
    }
    return { event, anchor, run };
  });
  ranked.sort((left, right) => {
    let anchorOrder = Number(!!left.anchor) - Number(!!right.anchor);
    if (left.anchor && right.anchor) anchorOrder = byTime(left.anchor, right.anchor);
    return anchorOrder || left.run - right.run || bySequence(left.event, right.event);
  });
  return ranked.map(({ event }) => event);
}

/** Recovered files update the existing message without adding it again or replacing its actions. */
export function mergeConversationEvent(events, event) {
  events = withoutDeleted(events);
  if (deletedIds.has(event.id)) return events;
  const index = events.findIndex((previous) => previous.id === event.id);
  if (index < 0) return orderConversationEvents([...events, event]);
  const previous = events[index];
  if (!event.attachments?.length || previous.conversation !== event.conversation
    || previous.seq !== event.seq || previous.sender !== event.sender || previous.kind !== event.kind
    || previous.text !== event.text || previous.source_event !== event.source_event
    || JSON.stringify(previous.attachments ?? []) === JSON.stringify(event.attachments)) return events;
  return events.map((entry, position) => position === index ? { ...entry, attachments: event.attachments } : entry);
}
