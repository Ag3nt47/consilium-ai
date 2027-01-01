/** A plain summon just focuses the box. A note is acknowledged only after the live box holds it. */
export function receiveQuickPrompt(box, note) {
  if (!box) return null;
  if (!note) {
    box.focus();
    return null;
  }
  if (typeof note.id !== "string" || !note.id || typeof note.text !== "string" || !note.text.trim()) return null;
  const current = box.get();
  // Keep existing whitespace (including code indentation) and make a retry after a lost receipt safe.
  if (current !== note.text && !current.endsWith(`\n\n${note.text}`)) {
    box.set(current ? `${current}\n\n${note.text}` : note.text);
  }
  box.focus();
  return note.id;
}

/** Some WebKit versions clear isComposing on the keydown that ends composition. */
export function promptKey(event) {
  if (event.isComposing || event.keyCode === 229 || event.repeat) return null;
  if (event.key === "Escape") return "cancel";
  return event.key === "Enter" && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey ? "add" : null;
}
