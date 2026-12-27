export const FLASH_LIMIT: number;
export const FLASH_WIDTH: number;
export const FLASH_HEIGHT: number;
export interface Flashing { flashes: number; at: number }
export function brightness(pixels: ArrayLike<number>): number[];
export function flashMeter(fps: number): { add(values: readonly number[]): void; worst(): Flashing };
export function flashWarning(worst: Flashing): string;
