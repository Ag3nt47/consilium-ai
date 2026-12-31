import type { PaletteCommand, Tile } from "./registry";
export function mergeCommands(own: readonly PaletteCommand[], room: readonly PaletteCommand[], features: readonly PaletteCommand[]): PaletteCommand[];
export function tileCommands(tiles: readonly Tile[], open: (tile: Tile) => void): PaletteCommand[];
