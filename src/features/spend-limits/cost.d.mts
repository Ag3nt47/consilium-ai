import type { Limits, Price, Projection } from "./api";

export type Typed = { all: string; money: string; each: Record<string, string>; read: Record<string, string>; written: Record<string, string> };
export function parseLimits(fields: Typed, nameOf: (id: string) => string): Limits;
export function showCost(value: number | null): string;
export function costAt(usage: { read: number; written: number }, price?: Price): number | null;
export function nextEstimate(rows: Projection[], enabled: boolean): string;
export function sharedTokenWarning(rows: Projection[], enabled: boolean, used: number, limit: number | null): string;
