import type { AnimeData, AnimeShot, DrawingsData } from "./genui.mjs";
import type { PencilLook } from "./cel-draw.mjs";

export const STAGE: readonly [number, number];
export interface FilmLook {
  voices?: ReadonlyMap<string, { seconds: number; loud: number[] }>;
  lay?: (pen: CanvasRenderingContext2D, width: number, height: number, shot: AnimeShot, at: number) => void;
  look?: PencilLook;
  words?: boolean;
  subtitle?: (pen: CanvasRenderingContext2D, width: number, height: number, text: string) => void;
}
export function drawFilm(pen: CanvasRenderingContext2D, width: number, height: number, film: AnimeData, sheets: ReadonlyMap<string, DrawingsData>, time: number, how?: FilmLook): void;
export function drawSubtitle(pen: CanvasRenderingContext2D, width: number, height: number, text: string): void;
