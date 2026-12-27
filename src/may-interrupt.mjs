// One answer to "may the window move under the person now?", for whatever would do it unasked: a
// screen update that reloads the page, and a reconnect that opens another conversation.

/** Everything drawn as a dialog over the window, whether or not it says so to a screen reader. */
export const OPEN_DIALOG = '[aria-modal="true"], .modal-backdrop, .palette-backdrop, dialog[open]';
/** An editor in the Project Workspace that holds text its file does not have yet. */
export const UNSAVED_EDIT = ".workspace-edit-dirty";

/**
 * False while the person has something that would be lost or pulled away from them: text in the
 * message box, files waiting to be sent, a message on its way (a failure puts it back in the box),
 * an edit not saved to its file, an open dialog, another field they are typing in, or speech.
 */
export function mayInterrupt({ draft = "", attachments = 0, sending = false, unsavedEdits = 0, dialogOpen = false, editingOther = false, capturing = false }) {
  return !(draft.trim() || attachments > 0 || sending || unsavedEdits > 0 || dialogOpen || editingOther || capturing);
}
