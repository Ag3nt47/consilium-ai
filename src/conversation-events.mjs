/** Recovered files update the existing message without adding it again or replacing its actions. */
export function mergeConversationEvent(events, event) {
  const index = events.findIndex((previous) => previous.id === event.id);
  if (index < 0) return [...events, event];
  const previous = events[index];
  if (!event.attachments?.length || previous.conversation !== event.conversation
    || previous.seq !== event.seq || previous.sender !== event.sender || previous.kind !== event.kind
    || previous.text !== event.text || previous.source_event !== event.source_event
    || JSON.stringify(previous.attachments ?? []) === JSON.stringify(event.attachments)) return events;
  return events.map((entry, position) => position === index ? { ...entry, attachments: event.attachments } : entry);
}
