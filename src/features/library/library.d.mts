import type { Compared, LeftOut, ModelState } from "./api";
export function askedWords(query: string): string[];
export function marked(text: string, query: string): { text: string; hit: boolean }[];
export function citation(hit: { path: string; start: number; end: number }): string;
export function quoted(hit: { path: string; start: number; end: number; text: string }, place?: string): string;
export function searched(answer: { files: number; passages: number; left_out: LeftOut }): string;
export function method(model: ModelState): string;
export function comparison(found: Compared): string;
export function comparisonCoverage(found: Compared): string;
