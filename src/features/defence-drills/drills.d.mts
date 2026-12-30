import type { Tone } from "../kit";
import type { TileState } from "../tiles.mjs";
export interface Attempt { title: string; outcome: "held" | "through" | "not_played"; detail: string }
export interface Drill { id: string; title: string; attempts: Attempt[] }
export interface Run { ts: number; version: string; project: string; by_itself: boolean; drills: Drill[] }
export const OUTCOMES: Record<Attempt["outcome"], { tone: Tone; text: string }>;
export function outcome(attempt: Attempt): { tone: Tone; text: string };
export function summary(run: Run): { all: number; held: number; through: number; unknown: number };
export function verdict(attempts: readonly Attempt[]): { tone: Tone; text: string };
export function tileState(runs: readonly Run[]): TileState | null;
