export interface Program { name: string; installed: boolean; how: "before" | "starting" | "none"; asked: number | null }
export function programState(program: Program, on: boolean): { tone: "plain" | "good" | "info" | "warn" | "off"; text: string };
export function programNote(program: Program): string;
export function caughtAt(at: string): string;
