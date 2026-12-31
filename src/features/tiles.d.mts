export type StationId = "direct" | "know" | "build" | "guard" | "local" | "reach" | "measure" | "app";
export type StateKind = "failed" | "needs" | "working" | "on" | "off" | "ready";
export type StateFilter = "all" | "needs" | "working" | "on" | "off" | "ready";
/** What a tile says it is doing. `text` is the readout: a few words, such as "2 for you". */
export interface TileState { kind: StateKind; text?: string }
export type ShownState = Required<TileState>;
export const STATIONS: readonly { id: StationId; title: string; what: string }[];
export const STATES: Record<StateKind, { word: string; filter: Exclude<StateFilter, "all"> }>;
export function stationOfPane(pane: string): StationId;
export function tileState(from: { capability?: { on: boolean; saving?: boolean; known?: boolean } | null; reported?: TileState | null; own?: TileState | null }): ShownState;
export function countStates(states: readonly { kind: StateKind }[]): Record<StateFilter, number>;
export function passes(filter: StateFilter, state: { kind: StateKind }): boolean;
export function searchScore(query: string, tile: { title?: string; keywords?: string; note?: string }): number;
export function nextBox(key: string, at: number, boxes: readonly { left: number; top: number; width: number }[]): number;
export function memberState(agent: {
  id: string; available: boolean; path: string | null; local_power?: string | null; benched_until?: number | null; gemini_lowest_retry?: boolean;
  usage?: { remaining_percent: number; overall?: { remaining_percent: number } | null } | null;
}, speaking: readonly string[], now: number): { kind: StateKind; text: string; left: number | null };
