import type { FaceMood, FilmActor, FilmData, FilmKeys, FilmSay, FilmShot, ModelSound, SpokenShape } from "./genui.mjs";

export const TWOS: number;
export function shotAt(film: FilmData, time: number): { index: number; shot: FilmShot; start: number; at: number } | null;
export function shotStarts(film: FilmData): number[];
export function valueAt(keys: FilmKeys, at: number, ease?: boolean): number[];
export function actingAt(actor: Pick<FilmActor, "acts">, at: number): {
  clips: { play: string; time: number; weight: number }[]; mood: FaceMood; was: FaceMood; mix: number; look: [number, number]; shut: boolean;
};
export function blinkAt(seed: number, time: number): number;
export function syllables(text: string): { shape: SpokenShape; rest: boolean }[];
export function spokenAt(say: Pick<FilmSay, "text" | "seconds">): { shape: SpokenShape; rest: boolean; at: number; length: number }[];
export function mouthAt(shot: Pick<FilmShot, "say">, who: string, at: number): SpokenShape | "";
export function murmur(voice: number, shape: SpokenShape, bend: number, length: number): Pick<ModelSound, "layers">;
export function filmSounds(film: FilmData): { at: number; name: string; volume: number; sound: Pick<ModelSound, "layers"> }[];
