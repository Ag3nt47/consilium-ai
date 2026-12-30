import type { Tone } from "../kit";
import type { TileState } from "../tiles.mjs";
export type Severity = "serious" | "warning" | "note";
export interface Finding { rule: string; title: string; severity: Severity; control: string; why: string; path: string; line: number; excerpt: string }
export interface Point { risk: string; place: string; text: string; verdict: "open" | "confirmed" | "refuted"; answer: string }
export interface Reading { state: "working" | "done" | "failed"; conversation: string; red: string; blue: string; points: Point[]; ts: number; by_itself: boolean; cut: boolean; why: string | null }
export interface Review {
  id: string; project: string; name: string; what: "commit" | "open" | "whole"; commit: string; title: string; ts: number;
  files: number; added: number; removed: number; rules: number; findings: Finding[]; problems: string[]; reading: Reading | null;
}
export const SEVERITIES: readonly { id: Severity; label: string; tone: Tone }[];
export function counted(findings: readonly Finding[]): { id: Severity; label: string; tone: Tone; count: number }[];
export function verdict(review: Review): { tone: Tone; text: string };
export function place(finding: Finding): string;
export function what(review: Review): string;
export function size(review: Review): string;
export function reading(review: Review, running: readonly string[]): { tone: Tone; text: string } | null;
export function tileState(reviews: readonly Review[]): TileState | null;
