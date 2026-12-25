import type { SearchOutcome, SearchRow } from "./conversation-search.mjs";

export type MeaningPhase = "off" | "no_model" | "reading" | "indexing" | "waiting" | "paused" | "ready" | "problem";

export interface MeaningStatus {
  on: boolean;
  server: string;
  model: string;
  phase: MeaningPhase;
  /** What it waits for, or why it stopped. */
  note: string;
  /** Messages in the index, and messages there are. */
  indexed: number;
  total: number;
  /** Older messages left out because the index is at its size limit. */
  left_out: number;
  /** Messages with a part the model would not take. */
  skipped: number;
  /** The size of the index, also of one that was kept when the switch was turned off. */
  bytes: number;
  cap_bytes: number;
}
export interface MeaningHit {
  conversation: string;
  title: string;
  event: string;
  sender: string;
  ts: number;
  snippet: string;
}
export interface MeaningFound {
  /** Nearest first. */
  hits: MeaningHit[];
  status: MeaningStatus;
  /** Why the model could not be asked, when it could not. */
  problem: string | null;
}
export interface MeaningModel {
  server: string;
  program: string;
  model: string;
  /** Its server or its name says it is made for this. */
  known: boolean;
}

export const MEANING_SHOWN: number;
export function sizeWords(bytes: number): string;
export function similarHits(found: MeaningFound | null, outcome: SearchOutcome | null): MeaningHit[];
export function similarRows(hits: MeaningHit[]): SearchRow[];
export function canAsk(status: MeaningStatus | null): boolean;
export function coverageNote(status: MeaningStatus | null): string;
export function progressText(status: MeaningStatus): string;
export function modelChoices(found: MeaningModel[]): { known: (MeaningModel & { key: string })[]; unsure: (MeaningModel & { key: string })[] };
