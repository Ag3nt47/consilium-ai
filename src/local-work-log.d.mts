export type LocalWorkOutcome = "answered" | "handed_over" | "stopped" | "timed_out" | "error";

/** One turn of a local AI, as `local_work_log.rs` writes it. */
export interface LocalWorkTurn {
  id: string;
  ts: number;
  conversation: string;
  agent: string;
  model: string;
  computer: string;
  mode: "code" | "plan" | "debug" | null;
  asked: string;
  request_chars: number;
  request_cut: boolean;
  window_tokens: number | null;
  prompt_tokens: number | null;
  reply_tokens: number | null;
  requests: number;
  super_harness?: {
    route: string;
    routing_us: number;
    added_chars: number;
    direct: boolean;
    location: [number, number] | null;
  };
  duration_ms: number;
  /** Always null today: replies are not streamed. */
  first_token_ms: number | null;
  tokens_per_second: number | null;
  speed_from: "provider" | "wall_clock" | null;
  /** Null when the model gave none, and for turns older than the newest `detailed`. */
  thinking: string | null;
  thinking_chars: number;
  command_boxes: number;
  boxes_posted: number;
  corrections: string[];
  retries: number;
  steps: string[];
  handover: { to: string | null; reason: string } | null;
  replied: string;
  outcome: LocalWorkOutcome;
  error: string | null;
}

export interface LocalWorkSummary {
  model: string;
  computers: string[];
  turns: number;
  clean: number;
  cleanShare: number;
  speed: number | null;
  wait: number | null;
  handovers: number;
  stopped: number;
  failed: number;
  thought: number;
  topCorrection: { key: string; turns: number } | null;
}

export const SHOWN_ROWS: number;
export const COPIED_TROUBLE: number;
export const OUTCOMES: { id: LocalWorkOutcome; label: string }[];
export function outcomeLabel(id: string): string;
export function correctionLabel(key: string): string;
export function wentCleanly(turn: LocalWorkTurn): boolean;
export function modelsOf(turns: LocalWorkTurn[]): string[];
export function filterTurns(turns: LocalWorkTurn[], filter?: { model?: string; outcome?: string }): LocalWorkTurn[];
export function median(values: (number | null | undefined)[]): number | null;
export function summarize(turns: LocalWorkTurn[]): LocalWorkSummary[];
export function percentWords(share: number): string;
export function durationWords(ms: number | null | undefined): string;
export function speedWords(tokensPerSecond: number | null | undefined): string;
export function stamp(ts: number): string;
export function summaryLine(row: LocalWorkSummary): string;
export function summaryText(turns: LocalWorkTurn[], options?: { kept?: number }): string;
