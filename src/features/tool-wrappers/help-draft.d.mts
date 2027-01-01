import type { Tool } from "./api";

export interface HelpDraft { name: string; entries: string[] }
export const MAX_HELP: number;
export function draftFromHelp(text: string): HelpDraft;
export function draftChoices(tool: Tool, draft: HelpDraft | null): string[];
