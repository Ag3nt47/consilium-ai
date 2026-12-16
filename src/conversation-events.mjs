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
  let orderChanged = false;
  for (const event of incoming) {
    if (deletedIds.has(event.id)) continue;
    const index = positions.get(event.id);
    if (index === undefined) {
      if (result === events) result = events.slice();
      positions.set(event.id, result.length);
      result.push(event);
      orderChanged = true;
    } else {
      const updated = mergeConversationEvent([result[index]], event)[0];
      if (updated !== result[index]) {
        orderChanged ||= updated.source_order !== result[index].source_order;
        if (result === events) result = events.slice();
        result[index] = updated;
      }
    }
  }
  return orderChanged ? orderConversationEvents(result) : result;
}

function sourceKey(event) {
  const source = event.source_event ?? "";
  return source.slice(source.lastIndexOf("/") + 1) || event.id;
}

function journalTime(event) {
  const time = event.source_order?.time ?? event.ts;
  return Number.isFinite(time) && time > 0 ? time : 0;
}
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
  const sequences = new Map(events.map((event) => [sourceKey(event), event.seq]));
  let anchor = null;
  let run = 0;
  const ranked = events.slice().sort(bySequence).map((event) => {
    if (journalTime(event)) {
      anchor = event;
      run = 0;
    } else {
      run += 1;
    }
    const order = event.source_order;
    if (order?.time === 0) {
      const original = order.anchor;
      if (!original) return { event, anchor: null, run: order.run };
      const key = original.source.slice(original.source.lastIndexOf("/") + 1);
      return { event, anchor: { id: key, seq: sequences.get(key), ts: original.time }, run: order.run };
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

/** Apply verified file and ordering repairs without replacing the existing message or actions. */
export function mergeConversationEvent(events, event) {
  events = withoutDeleted(events);
  if (deletedIds.has(event.id)) return events;
  const index = events.findIndex((previous) => previous.id === event.id);
  if (index < 0) return orderConversationEvents([...events, event]);
  const previous = events[index];
  if (previous.conversation !== event.conversation || previous.seq !== event.seq
    || previous.sender !== event.sender || previous.kind !== event.kind
    || previous.text !== event.text || previous.source_event !== event.source_event) return events;
  const order = previous.source_order ?? event.source_order;
  const attachments = event.attachments?.length
    && JSON.stringify(previous.attachments ?? []) !== JSON.stringify(event.attachments)
    ? event.attachments : previous.attachments;
  if (order === previous.source_order && attachments === previous.attachments) return events;
  const updated = events.map((entry, position) => position === index
    ? { ...entry, attachments, ...(order ? { source_order: order } : {}) }
    : entry);
  return order === previous.source_order ? updated : orderConversationEvents(updated);
}
