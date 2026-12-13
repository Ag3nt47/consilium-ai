function sourceKey(event) {
  const source = event.source_event ?? "";
  return source.slice(source.lastIndexOf("/") + 1) || event.id;
}

/** Stable chronological order shared by the owner and every reconnected copy. */
export function orderConversationEvents(events) {
  return events.slice().sort((left, right) => {
    const leftTime = Number.isFinite(left.ts) ? left.ts : 0;
    const rightTime = Number.isFinite(right.ts) ? right.ts : 0;
    if (leftTime && rightTime && leftTime !== rightTime) return leftTime - rightTime;
    if (!leftTime || !rightTime) {
      const sequence = (left.seq ?? 0) - (right.seq ?? 0);
      if (sequence) return sequence;
    }
    return sourceKey(left).localeCompare(sourceKey(right));
  });
}

/** Recovered files update the existing message without adding it again or replacing its actions. */
export function mergeConversationEvent(events, event) {
  const index = events.findIndex((previous) => previous.id === event.id);
  if (index < 0) return orderConversationEvents([...events, event]);
  const previous = events[index];
  if (!event.attachments?.length || previous.conversation !== event.conversation
    || previous.seq !== event.seq || previous.sender !== event.sender || previous.kind !== event.kind
    || previous.text !== event.text || previous.source_event !== event.source_event
    || JSON.stringify(previous.attachments ?? []) === JSON.stringify(event.attachments)) return events;
  return events.map((entry, position) => position === index ? { ...entry, attachments: event.attachments } : entry);
}
