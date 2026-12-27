export const OPEN_DIALOG: string;
export const UNSAVED_EDIT: string;
export type HeldWork = {
  draft?: string;
  attachments?: number;
  sending?: boolean;
  unsavedEdits?: number;
  dialogOpen?: boolean;
  editingOther?: boolean;
  capturing?: boolean;
};
export function mayInterrupt(held: HeldWork): boolean;
