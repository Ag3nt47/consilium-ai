import type { Tone } from "../kit";
import type { Ran, Report } from "./api";
export function size(bytes: number): string;
export function ended(ran: Ran): string;
export function outcome(report: Report): { tone: Tone; badge: string; text: string };
export function limits(report: Report): string;
export function reportText(report: Report, most?: number): string;
export function diffLines(diff: string): { text: string; kind: "place" | "more" | "less" | "same" }[];
