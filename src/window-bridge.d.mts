import type { AgentActivity, AgentInfo, SystemPressure, TaskBoard, TaskOp } from "./api";
import type { LiveItem } from "./live-progress.mjs";

export type BridgeTopic = "tasks" | "ais" | "running" | "computer";
export type WindowTaskOp = Extract<TaskOp, { op: "add" | "take" | "done" | "reopen" | "block" | "hand" | "priority" }>;
export type BridgeMessage =
  | { kind: "ask"; id: string; topic: BridgeTopic }
  | { kind: "watch"; topics: BridgeTopic[] }
  | { kind: "say"; text: string }
  | { kind: "task"; id: string | null; op: WindowTaskOp }
  | { kind: "invalid"; id: string | null; error: string };
export interface WindowTask {
  id: number; title: string; status: "todo" | "doing" | "blocked" | "done"; owner: string | null; ownerName: string | null;
  priority: string; effort: string | null; note: string | null; updated: number;
}
export interface WindowAi { id: string; name: string; local: boolean; working: boolean; doing: string | null; since: number | null; plan: { done: number; of: number } | null }
export interface WindowRunning { id: string; title: string; detail: string; state: "running" | "done" | "failed"; percent: number | null; secondsLeft: number | null; startedAt: number | null }
export interface WindowComputer { cpu: number; memory: number; cores: number; memoryMb: number; freeMemoryMb: number | null; ais: Record<string, number> }
export interface BridgeSources {
  tasks(): Promise<WindowTask[]> | WindowTask[];
  ais(): WindowAi[];
  running(): WindowRunning[];
  computer(): WindowComputer | null;
  applyTask(op: WindowTaskOp): Promise<unknown> | unknown;
  say(text: string): void;
}
export interface WindowBridge {
  readonly allowed: boolean;
  readonly asked: boolean;
  receive(data: unknown): void;
  allow(): void;
  refuse(): void;
  tick(): void;
  reset(): void;
}
export const BRIDGE_VERSION: 1;
export const BRIDGE_TOPICS: readonly BridgeTopic[];
export const MAX_SAY_CHARS: number;
export const MAX_TITLE_CHARS: number;
export const WATCH_MS: number;
export const MAX_CHANGES_PER_MINUTE: number;
export function taskChange(op: unknown, priorities?: readonly string[]): WindowTaskOp | null;
export function readBridgeMessage(data: unknown): BridgeMessage | null;
export function tasksForWindow(board: TaskBoard | null | undefined, nameOf?: (id: string) => string): WindowTask[];
export function aisForWindow(agents: readonly AgentInfo[], activities?: Record<string, AgentActivity>, conversation?: string | null): WindowAi[];
export function runningForWindow(items: readonly LiveItem[], at: number, estimate?: (item: LiveItem, at: number) => { percent: number | null; remainingMs: number | null }): WindowRunning[];
export function computerForWindow(pressure: SystemPressure | null | undefined): WindowComputer | null;
export interface WindowLine {
  connect(port: MessagePort, address: string): void;
  send(message: Record<string, unknown>): void;
  close(): void;
}
export function addToDraft(draft: string, said: string): string;
export function fromOpenAddress(reported: unknown, address: string | undefined): boolean;
export function createWindowLine(options: { onMessage: (data: unknown) => void; onAway: () => void }): WindowLine;
export function createWindowBridge(options: {
  send: (message: Record<string, unknown>) => void;
  sources: BridgeSources;
  working?: () => boolean;
  now?: () => number;
  onAsk?: () => void;
}): WindowBridge;
