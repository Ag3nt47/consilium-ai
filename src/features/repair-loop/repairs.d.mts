import type { Tone } from "../kit";
import type { TileState } from "../tiles.mjs";
export interface Step { ts: number; text: string; passed: boolean | null; output: string }
export interface Repair {
  id: string; project: string; fault: string; command: string; tries: number; state: "test" | "fix" | "ready" | "merged" | "gave_up" | "stopped";
  home: string; conversation: string | null; started: number; ended: number | null; base: string | null; branch: string; steps: Step[]; why: string | null; files: string[];
}
export function stateOf(repair: Repair): { tone: Tone; text: string };
export function atWork(repair: Repair): boolean;
export function runs(repair: Repair): { count: number; failed: number; last: Step | null };
export function tileState(repairs: readonly Repair[]): TileState | null;
