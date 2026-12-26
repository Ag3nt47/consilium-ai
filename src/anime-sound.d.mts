import type { AnimeData, AnimeSay } from "./genui.mjs";

/** A recording of one line: what is heard, and how loud it is for the mouth to follow. */
export interface Voice { buffer: AudioBuffer; seconds: number; loud: number[] }
export function filmLines(film: AnimeData): (AnimeSay & { start: number })[];
export function matchVoices(names: string[], lines: readonly { id: string }[]): { files: Map<string, number>; unknown: string[] };
export function loudness(samples: ArrayLike<number>, rate: number, per?: number): number[];
export function spoken(lines: readonly { id: string; start: number }[], voices: ReadonlyMap<string, { seconds: number }>, pause?: number): [number, number][];
export function scheduleAnime(context: AudioContext | OfflineAudioContext, out: AudioNode, film: AnimeData, voices: ReadonlyMap<string, Voice>, when: number, from?: number): void;
