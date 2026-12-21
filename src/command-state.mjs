const REF = /\(command ref ([^\s#)]+)#(\d+)\)/g;

export const UNKNOWN_OUTCOME = "This command was started earlier, but its result wasn't saved, so it won't run again (outcome unknown).";

export function unknownOutcomeNote(eventId, index) {
  return UNKNOWN_OUTCOME + "\n(command ref " + eventId + "#" + index + ")";
}

export function handledCommands(events) {
  const out = new Map();
  const localIds = new Set(events.flatMap((event) => event.id && !event.source_event ? [event.id] : []));
  const aliases = new Map();
  for (const event of events) {
    const source = /^ev:[^/]+\/([^/]+)$/.exec(event.source_event ?? "");
    if (!event.id || !event.via || !source || event.sender === "human" || event.sender === "consilium") continue;
    aliases.set(event.source_event, event.id);
    // Older peer command receipts name the original event UUID. Resolve that legacy spelling
    // only when it identifies exactly one imported event and cannot name a local event.
    if (!localIds.has(source[1])) {
      if (!aliases.has(source[1])) aliases.set(source[1], event.id);
      else if (aliases.get(source[1]) !== event.id) aliases.set(source[1], null);
    }
  }
  const write = (id, index, state) => {
    const ids = [id];
    const alias = aliases.get(id);
    if (alias && alias !== id) ids.push(alias);
    for (const eventId of ids) {
      const key = eventId + "#" + index;
      if (state !== "unknown" || !out.has(key)) out.set(key, state);
    }
  };
  for (const event of events) {
    if (event.sender === "human" && event.kind === "message") {
      for (const match of event.text.matchAll(REF)) {
        write(match[1], match[2], /^\s*Denied command/i.test(event.text) ? "denied" : "ran");
      }
    } else if (event.sender === "consilium" && event.kind === "system") {
      for (const match of event.text.matchAll(REF)) {
        if (event.text === unknownOutcomeNote(match[1], Number(match[2]))) {
          write(match[1], match[2], "unknown");
        }
      }
    }
  }
  return out;
}
