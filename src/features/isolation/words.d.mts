export type Rung = "machine" | "container" | "sandbox" | "copy";
export interface IsolationSettings { floor: Rung; network: boolean; image: string; emulate: boolean }
export interface RungRow { rung: Rung; state: "works" | "missing" | "untested"; detail: string }
export interface KeptCopy { id: string; ts: number; conversation: string; agent: string; project: string; files: string[] }
export interface IsolationView { settings: IsolationSettings; rungs: RungRow[]; used: Rung | null; copy_possible: boolean; copies: KeptCopy[]; images: string[] }
export const RUNGS: readonly { id: Rung; name: string; keeps: string }[];
export function rungName(id: string): string;
export function usedText(view: IsolationView, on: boolean): string;
export function rungState(row: RungRow, view: IsolationView, on: boolean): { tone: "plain" | "good" | "info" | "off"; text: string };
