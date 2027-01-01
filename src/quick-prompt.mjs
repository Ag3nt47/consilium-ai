/** One receipt identity per add attempt; an unchanged failed offer can be retried. */
export function quickPromptOffer(previous, text, makeId = () => globalThis.crypto.randomUUID()) {
  return previous?.text === text ? previous : { id: makeId(), text };
}

/** Remember accepted offers in this main window, not by matching the text of the
 * current composer. An identical new note is intentional; a retry of an older
 * one must not append to another conversation after the user switches drafts. */
export function createQuickPromptReceiver(limit = 64) {
  const accepted = new Map();
  return (box, note) => {
    if (!note) {
      box?.focus();
      return null;
    }
    if (typeof note.id !== "string" || !note.id || typeof note.text !== "string" || !note.text.trim()) return null;
    if (accepted.has(note.id)) return accepted.get(note.id) === note.text ? note.id : null;
    if (!box) return null;
    const current = box.get();
    box.set(current ? `${current}\n\n${note.text}` : note.text);
    accepted.set(note.id, note.text);
    if (accepted.size > limit) accepted.delete(accepted.keys().next().value);
    box.focus();
    return note.id;
  };
}

/** Some WebKit versions clear isComposing on the keydown that ends composition. */
export function promptKey(event) {
  if (event.isComposing || event.keyCode === 229 || event.repeat) return null;
  if (event.key === "Escape") return "cancel";
  return event.key === "Enter" && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey ? "add" : null;
}
