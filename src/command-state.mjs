const REF = /\(command ref ([^\s#)]+)#(\d+)\)/g;

export const UNKNOWN_OUTCOME = "This command was started earlier, but its result wasn't saved, so it won't run again (outcome unknown).";

export function unknownOutcomeNote(eventId, index) {
  return UNKNOWN_OUTCOME + "\n(command ref " + eventId + "#" + index + ")";
}

export function handledCommands(events) {
  const out = new Map();
  for (const event of events) {
    if (event.sender === "human" && event.kind === "message") {
      for (const match of event.text.matchAll(REF)) {
        out.set(match[1] + "#" + match[2], /^\s*Denied command/i.test(event.text) ? "denied" : "ran");
      }
    } else if (event.sender === "consilium" && event.kind === "system") {
      for (const match of event.text.matchAll(REF)) {
        const key = match[1] + "#" + match[2];
        if (event.text === unknownOutcomeNote(match[1], Number(match[2])) && !out.has(key)) {
          out.set(key, "unknown");
        }
      }
    }
  }
  return out;
}
