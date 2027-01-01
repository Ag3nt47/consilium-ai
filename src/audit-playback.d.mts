import type { AuditEntry } from "./qol";
export const PLAYBACK_LIMIT: number;
export type PlaybackSnapshot = { total: number; rows: Omit<AuditEntry, "seq">[] };
export type PlaybackState = { index: number; playing: boolean };
export type PlaybackMove = "play" | "pause" | "reset" | "tick" | number;
export function capturePlayback(entries: AuditEntry[]): PlaybackSnapshot;
export function stillVisible(snapshot: PlaybackSnapshot, entries: AuditEntry[]): boolean;
export function movePlayback(state: PlaybackState, action: PlaybackMove, count: number): PlaybackState;
