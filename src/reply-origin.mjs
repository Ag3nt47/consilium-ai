// PeerLink keeps the original node and event ID when importing a journal entry.
export function linkedOrigin(source) {
  const match = /^ev:([a-zA-Z0-9._-]{1,64})\/([a-zA-Z0-9._-]{1,128})$/.exec(source);
  return match && { node: match[1], event: match[2] };
}

/** Does a saved, addressed answer belong to this card or action deck? */
export function matchesReplyOrigin(owner, recipient, receipt) {
  if (recipient?.agent !== owner.sender || typeof recipient?.node !== "string") return false;
  if (owner.sourceEvent == null) {
    // At home the journal has only the original event ID. A synced reply
    // addressed locally on another computer belongs to that computer.
    return recipient.event === owner.eventId && (recipient.node !== "" || receipt.source_event == null);
  }
  const origin = linkedOrigin(owner.sourceEvent);
  if (!origin || recipient.event !== origin.event) return false;
  // An empty node means local to the computer that wrote the answer.
  const node = recipient.node || linkedOrigin(receipt.source_event)?.node;
  return node === origin.node;
}
