import type { AgentDraft, ChatEvent, LinkPeer, TurnState } from "../../api";
export interface Working { conversation: string; agent: string; began: number; first: number | null; length: number; marks: [number, number][] }
export interface Answer { at: number; first: number | null; whole: number }
export interface Measured { working: Record<string, Working>; answers: Record<string, Answer[]> }
export interface Line { agent: string; count: number; first: number | null; whole: number | null; slowest: number }
export const KEEP: number;
export const RATE_MS: number;
export function fresh(): Measured;
export function hearTurn(state: Measured, turn: TurnState, now: number): Measured;
export function hearDraft(state: Measured, draft: AgentDraft, now: number): Measured;
export function hearAnswer(state: Measured, event: Pick<ChatEvent, "conversation" | "sender" | "kind" | "via" | "source_event">, now: number): Measured;
export function rate(working: Working, now: number): number | null;
export function middle(numbers: (number | null)[]): number | null;
export function summary(state: Measured): Line[];
export function hearPeers(seen: Record<string, (number | null)[]>, peers: LinkPeer[]): Record<string, (number | null)[]>;
export function time(ms: number | null): string;
