import type { Tone } from "../kit";
export interface Pack { id: string; project: string; commit: string; created_ms: number; files: number; findings: Record<string, number> }
export interface Checked { good: boolean; faults: string[]; signer: string | null; ours: boolean; project: string; created_ms: number }
export function findingsText(findings: Record<string, number>): string;
export function checkedText(checked: Checked): { tone: Tone; text: string; note: string };
export function grouped(fingerprint: string): string;
