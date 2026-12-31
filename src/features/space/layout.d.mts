import type { Code, History } from "./api";
export interface SpaceNode { id: string; label: string; detail: string; group: string; sender?: string; size: number; x: number; y: number; z: number }
export interface SpaceGraph { nodes: SpaceNode[]; edges: [number, number][]; groups: { name: string; count: number }[]; hidden: number }
export const MOST: number;
export function partOf(path: string): string;
export function layoutCode(code: Code): SpaceGraph;
export function layoutHistory(history: History): SpaceGraph;
export function layoutDebate(events: readonly { id: string; kind: string; sender: string; text: string }[], nameOf: (sender: string) => string): SpaceGraph;
export function neighbours(edges: readonly [number, number][], at: number): { to: number[]; from: number[] };
