export type LiveOutcome = "success" | "failed" | "ended";
export interface LiveItemInput {
  id: string;
  title: string;
  detail?: string;
  percent?: number | null;
  startedAt?: number | null;
  historyKey?: string;
  showAfterMs?: number;
  staleAfterMs?: number;
  endsAt?: number;
}
export interface LiveItem extends LiveItemInput {
  state: "running" | LiveOutcome;
  updatedAt: number;
  expectedMs: number | null;
  hidden?: boolean;
  endedAt?: number;
  tookMs?: number | null;
}
export interface LiveProgressStore {
  subscribe(observer: () => void): () => void;
  getSnapshot(): readonly LiveItem[];
  post(item: LiveItemInput): void;
  finish(id: string, outcome?: LiveOutcome, result?: { elapsedMs?: number; detail?: string }): void;
  remove(id: string, state?: LiveItem["state"]): void;
  dismiss(id: string): void;
  sweep(): void;
}
export const DONE_MS: number;
export const FAILED_MS: number;
export function createLiveProgress(options?: { now?: () => number; storage?: Pick<Storage, "getItem" | "setItem"> | null }): LiveProgressStore;
export function isVisible(item: LiveItem, at: number): boolean;
export function estimate(item: LiveItem, at: number): { percent: number | null; remainingMs: number | null; estimated: boolean; overdue: boolean };
export function duration(ms: number): string;
export function statusText(item: LiveItem, at: number): string;
export function describeCommand(code: string): { title: string; line: string; repeats: boolean };
export const liveProgress: LiveProgressStore;
