export type StatusBlock =
  | { type: "text"; text: string }
  | { type: "bar"; label: string; percent: number | null; note: string }
  | { type: "timer"; label: string; endsAt: number | null; startedAt: number | null }
  | { type: "steps"; items: { text: string; state: "done" | "doing" | "todo" | "failed" }[] }
  | { type: "stats"; items: { label: string; value: string }[] }
  | { type: "spark"; label: string; values: number[] }
  | { type: "buttons"; items: { label: string; say: string }[] };

export interface StatusBox {
  id: string;
  title: string;
  state: "running" | "done" | "failed";
  close: boolean;
  blocks: StatusBlock[];
}

export interface LiveStatusBox {
  key: string;
  sender: string;
  by: string;
  at: number;
  box: StatusBox;
}

export const STATUS_LANGUAGES: Set<string>;
export const MAX_STATUS_BYTES: number;
export const MAX_BLOCKS: number;
export const MAX_LIVE_BOXES: number;
export const QUIET_MS: number;
export const DONE_MS: number;
export const FAILED_MS: number;
export function isStatusLanguage(language: unknown): boolean;
export function parseStatusBox(source: string, at?: number): { ok: true; box: StatusBox } | { ok: false; error: string };
export function liveStatusBoxes(
  events: readonly { sender: string; kind: string; text: string; ts: number }[],
  now: number,
  nameOf?: (sender: string) => string,
): LiveStatusBox[];
export function timerText(timer: { endsAt: number | null; startedAt: number | null }, now: number): string;
export function sparkPath(values: readonly number[], width: number, height: number): string;
export function briefText(box: StatusBox, now: number): string;
