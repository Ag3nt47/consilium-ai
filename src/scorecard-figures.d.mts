export interface TaskCounts {
  tasks_taken: number;
  tasks_finished: number;
  tasks_handed_on: number;
  tasks_blocked: number;
  tasks_reopened: number;
}

/** One AI's counts over a window, as `scorecard.rs` sends them. */
export interface ScorecardFacts extends TaskCounts {
  /** The AI's id in the council. */
  agent: string;
  /** The models that answered, where the AI's tool or its work log names one. */
  models: string[];
  answered: number;
  could_not_answer: number;
  input_tokens: number;
  output_tokens: number;
  /** Turns whose provider reported tokens. */
  token_turns: number;
  /** Milliseconds to answer, one for each timed turn that ended in an answer. */
  waits_ms: number[];
  task_kinds?: Record<string, TaskCounts>;
  commands_succeeded: number;
  commands_failed: number;
  commands_unknown: number;
  commands_denied: number;
  /** From the local work log; all zero for a cloud AI. */
  local_turns: number;
  local_corrected: number;
  local_handed_over: number;
  local_checks_failed: number;
  /** Tokens a second, one for each local turn that has a speed. */
  speeds: number[];
}

/** What the scorecard window is given. */
export interface ScorecardReport {
  /** Most recent opt-in completion check for this chat in the current app session. */
  audit?: { agent: string; at: number; reason: string } | null;
  from: number;
  to: number;
  /** Whether cloud turns are being timed now, and local turns logged. */
  cloud_turn_log: boolean;
  local_work_log: boolean;
  /** Every AI with a record in the window, over all conversations on this computer. */
  overall: ScorecardFacts[];
  /** The open conversation's project folder name, when it has one. */
  project: string | null;
  /** The same counts from that project's conversations only. */
  here: ScorecardFacts[];
  read: {
    conversations: number;
    conversations_left_out: number;
    logs_shortened: number;
    cloud_turns: number;
    local_turns: number;
    took_ms: number;
  };
}

/** One AI's figures. A share or a typical value is null when it rests on too few samples. */
export interface ScoreRow {
  agent: string;
  models: string[];
  answered: number;
  couldNotAnswer: number;
  timedTurns: number;
  typicalWait: number | null;
  slowWait: number | null;
  inputTokens: number;
  outputTokens: number;
  tokenTurns: number;
  tasksTaken: number;
  tasksFinished: number;
  tasksHandedOn: number;
  tasksBlocked: number;
  tasksReopened: number;
  finishedShare: number | null;
  commandsRun: number;
  commandsJudged: number;
  commandsFailed: number;
  commandsDenied: number;
  failedShare: number | null;
  localTurns: number;
  localCorrected: number;
  localHandedOver: number;
  localChecksFailed: number;
  correctedShare: number | null;
  speedTurns: number;
  typicalSpeed: number | null;
  /** Nothing at all is recorded for it in the window. */
  empty: boolean;
}

export interface ScoreCell {
  main: string;
  note: string;
}

export type ScorecardWindowId = "today" | "7d" | "30d";

export const MIN_SAMPLES: number;
export const MIN_TAIL_SAMPLES: number;
export const TOO_FEW: string;
export const TASK_KINDS: Readonly<Record<string, string>>;
export const FAIRNESS: string;
export const WINDOWS: { id: ScorecardWindowId; label: string; days: number; words: string }[];
export function windowOf(id: string): { id: ScorecardWindowId; label: string; days: number; words: string };
export function windowStart(id: string, now?: number): number;
export function percentile(values: (number | null | undefined)[], share: number): number | null;
export function enough(samples: number, min?: number): boolean;
export function shareWords(part: number, whole: number, min?: number): string;
export function compact(value: number): string;
export function scoreRow(facts: Partial<ScorecardFacts> | null | undefined, taskKind?: string): ScoreRow;
export function scoreRows(facts: ScorecardFacts[], memberIds: string[], taskKind?: string): { rows: ScoreRow[]; others: string[] };
export function turnsCell(row: ScoreRow): ScoreCell;
export function timeCell(row: ScoreRow): ScoreCell;
export function tokensCell(row: ScoreRow): ScoreCell;
export function tasksCell(row: ScoreRow): ScoreCell;
export function commandsCell(row: ScoreRow): ScoreCell;
export function localCell(row: ScoreRow): ScoreCell;
export function plausibleRange(part: number, whole: number): [number, number];
export function suggestion(
  rows: ScoreRow[],
  options?: { names?: Record<string, string>; project?: string | null; window?: string },
): { lines: string[]; ahead: string | null };
export function summaryLines(row: ScoreRow, displayName: string): string[];
export function summaryText(
  report: ScorecardReport | null,
  options?: { memberIds?: string[]; names?: Record<string, string>; scope?: "all" | "project"; window?: string; taskKind?: string },
): string;
