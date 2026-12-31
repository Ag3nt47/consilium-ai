export interface TermLine { n: number; from: "command" | "out" | "err"; text: string }
export interface LiveRun { id: number; conversation: string; agent: string; what: "turn" | "box" | "beside"; started: number; ended: number | null; program: boolean; command: string | null; lines: TermLine[] }
export interface FreezeDone { ended: number; forced: number; asked_again: number; elsewhere: number }
export type FreezeAction = "interrupt" | "kill" | "restart";
export interface FreezeRow { id: string; name: string; since: number | null; command: string | null; state: "working" | "off" | "resting"; can: Record<FreezeAction, boolean> }
export function howLong(ms: number): string;
export function inOrder(runs: readonly LiveRun[]): LiveRun[];
export function freezeRows(members: readonly { id: string; name: string }[], runs: readonly LiveRun[], off: readonly string[]): FreezeRow[];
export function doneText(action: FreezeAction, done: FreezeDone, name?: string): string;
