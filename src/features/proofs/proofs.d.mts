import type { Tone } from "../kit";
import type { Report, Verdict } from "./api";
export function verdict(report: Report): { tone: Tone; badge: string; text: string };
export const theoremMark: Record<Verdict, [Tone, string] | undefined>;
export function reportText(report: Report): string;
export function heading(text: string): string;
