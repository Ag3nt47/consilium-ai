export interface Note { root: string; content: string; revision: string }
export function editorText(content: string): string;
export function noteEdit(note: Note, draft: string): { root: string; base: string; content: string };
