export interface PatchLine { n: number; text: string }
export type PatchRow = { gap: string } | { gap?: undefined; left: PatchLine | null; right: PatchLine | null };
export interface PatchFile { path: string; from: string | null; how: "added" | "changed" | "deleted" | "renamed"; added: number; removed: number; rows: PatchRow[] }
export function filesOf(patch: string): PatchFile[];
