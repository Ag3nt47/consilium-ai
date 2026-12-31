export interface Docked { conversation: string; id: string; folded: boolean }
export const MOST: number;
export function keyOf(card: { conversation: string; id: string }): string;
export function readDock(text: string | null): Docked[];
export function toggled(dock: readonly Docked[], card: { conversation: string; id: string }): Docked[] | null;
export function moved(dock: readonly Docked[], key: string, by: 1 | -1): Docked[];
export function folded(dock: readonly Docked[], key: string): Docked[];
