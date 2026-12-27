import type { LiveItemInput, LiveProgressStore } from "./live-progress.mjs";

export interface ProgressLine {
  title: string;
  percent: number | null;
  leftMs: number | null;
  state: "running" | "success" | "failed";
  detail: string;
}
export interface ProgressReport extends LiveItemInput {
  state: ProgressLine["state"];
  updatedAt: number;
  seenAt: number;
}
interface MessageEvent { sender: string; kind: string; text: string; ts: number }
export const QUIET_MS: number;
export function parseDuration(text: string): number | null;
export function parseProgressLine(line: string): ProgressLine | null;
export function progressFromMessages(events: readonly MessageEvent[], nameOf?: (sender: string) => string): ProgressReport[];
export function followMessages(store: LiveProgressStore, options?: { now?: () => number }): {
  update(events: readonly MessageEvent[], nameOf?: (sender: string) => string): void;
  stop(): void;
};
