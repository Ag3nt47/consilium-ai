// Ids deleted while this window is open; late batches must never show them again.
const deletedIds = new Set();
/** Remember a deleted message so later merges never add it back. */
export function markDeleted(id) { deletedIds.add(id); }
// A snapshot read before a deletion landed may still hold the deleted message.
function withoutDeleted(events) {
  return events.some((event) => deletedIds.has(event.id))
    ? events.filter((event) => !deletedIds.has(event.id))
    : events;
}

/** Merge a bounded repair page while retaining events received during a snapshot read. */
export function mergeConversationEvents(events, incoming) {
  events = withoutDeleted(events);
  const positions = new Map(events.map((event, index) => [event.id, index]));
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
    } else {
      const updated = mergeConversationEvent([result[index]], event)[0];
      if (updated !== result[index]) {
        if (result === events) result = events.slice();
        result[index] = updated;
      }
    }
  }
  // Preserve journal order here; original-time projection is a separate reconnect change.
  return inserted ? result.sort((left, right) => left.seq - right.seq) : result;
}

/** Recovered files update the existing message without adding it again or replacing its actions. */
export function mergeConversationEvent(events, event) {
  events = withoutDeleted(events);
  if (deletedIds.has(event.id)) return events;
  const index = events.findIndex((previous) => previous.id === event.id);
  if (index < 0) return [...events, event];
  const previous = events[index];
  if (!event.attachments?.length || previous.conversation !== event.conversation
    || previous.seq !== event.seq || previous.sender !== event.sender || previous.kind !== event.kind
    || previous.text !== event.text || previous.source_event !== event.source_event
    || JSON.stringify(previous.attachments ?? []) === JSON.stringify(event.attachments)) return events;
  return events.map((entry, position) => position === index ? { ...entry, attachments: event.attachments } : entry);
}
