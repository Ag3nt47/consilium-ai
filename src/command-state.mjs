const REF = /\(command ref ([^\s#)]+)#(\d+)\)/g;
const AUDIT = /```consilium-command-audit\s*\n([^\n]+)\n```/g;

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
      for (const match of event.text.matchAll(AUDIT)) {
        try {
          const audit = JSON.parse(match[1]);
          if (
            audit.version === 1 && audit.action === "deny" && audit.status === "denied" &&
            typeof audit.source_local_event_id === "string" && /^[a-f0-9]{64}$/.test(audit.source_sha256) &&
            Number.isSafeInteger(audit.index) && audit.index >= 0
          ) {
            const source = events.find((candidate) =>
              candidate.id === audit.source_local_event_id ||
              (typeof audit.source_event_id === "string" && candidate.source_event === audit.source_event_id)
            );
            out.set((source?.id ?? audit.source_local_event_id) + "#" + audit.index, "denied");
          }
        } catch {
          // A malformed or quoted audit fence is display text, never command authority.
        }
      }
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
