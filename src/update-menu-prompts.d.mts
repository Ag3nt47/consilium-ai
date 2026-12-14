export function folderContains(parent: string | null | undefined, child: string | null | undefined): boolean;
export function focusPrompt(picks: { path: string | null; label: string }[]): string;
export function updateAllPrompt(root: string | null, projects: { path: string | null; github: string }[]): string;
export function focusScope(picks: { path: string; label: string }[], root: string): string;
