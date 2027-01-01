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

// A held Enter can arrive in the newly focused main webview as a fresh keydown.
// Keep focus here until the same control sees the matching physical release.
export function quickPromptKeys() {
  let down = null;
  function reset() { down = null; }
  function press(event) {
    if (event.key === "Enter" && event.repeat && !event.isComposing && event.keyCode !== 229 &&
        !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey) return "hold";
    const action = promptKey(event);
    down = action === "add" ? { target: event.target, code: event.code } : null;
    return down ? "hold" : action;
  }
  function release(event) {
    if (event.key !== "Enter") return false;
    const start = down;
    reset();
    return !!start && event.target === start.target && event.code === start.code && promptKey(event) === "add";
  }
  return { press, release, reset };
}
