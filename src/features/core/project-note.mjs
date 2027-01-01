/** A textarea uses LF even when the source file uses CRLF. Preserve a
 * consistent line ending on save and refuse to flatten mixed files. */
export function editorText(content) {
  return content.replace(/\r\n?/g, "\n");
}

export function noteEdit(note, draft) {
  const endings = new Set(note.content.match(/\r\n|\r|\n/g));
  if (endings.size > 1) throw new Error("Mixed line endings. Use an editor that preserves them for this file.");
  const content = editorText(draft).replace(/\n/g, endings.values().next().value ?? "\n");
  if (new TextEncoder().encode(content).length > 512 * 1024 || content.includes("\0")) {
    throw new Error("Use plain text up to 512 KiB.");
  }
  return { root: note.root, base: note.revision, content };
}
