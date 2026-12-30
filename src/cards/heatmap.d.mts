import type { CardKind, HeatmapData } from "./index.mjs";
export function range(data: HeatmapData): { low: number; high: number; part(value: number): number };
export const heatmap: CardKind;
