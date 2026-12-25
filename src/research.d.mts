export interface ResearchJob {
  id: string;
  agents: string[];
  conversation: string;
  topic: string;
  project: string;
  format: string;
  schedule: "once" | "daily" | "start";
  /** "HH:MM", or "" for the first time the app is open that day. */
  at: string;
  weekdays: boolean;
  /** Messages this routine was sent as, newest first. */
  runs: { at: number; event: string }[];
  enabled: boolean;
  lastDay: string;
  lastStart: string;
  lastRun: number;
}
export interface ResearchChoice { id: string; label: string; note?: string; ask?: string }
interface AgentLike { id: string; name: string; member: boolean; available?: boolean }
interface ConversationLike { id: string }
interface StorageLike { getItem(key: string): string | null; setItem(key: string, value: string): void }

export const RESEARCH_KEY: string;
export const MAX_ROUTINES: number;
export const MAX_TOPIC: number;
export const MAX_AT_START: number;
export const MAX_AGENTS: number;
export const MAX_RUNS: number;
export const SCHEDULES: ResearchChoice[];
export const FORMATS: ResearchChoice[];
export function normalizeJob(input: (Partial<ResearchJob> & { agent?: string }) | Record<string, unknown>): { job?: ResearchJob; error?: string };
export function researchMessage(job: ResearchJob, options?: { routine?: boolean }): string;
export function localDay(date?: Date): string;
export function loadRoutines(storage: StorageLike | null | undefined): ResearchJob[];
export function saveRoutines(storage: StorageLike | null | undefined, routines: ResearchJob[]): boolean;
export function upsertRoutine(routines: ResearchJob[], job: ResearchJob): { routines?: ResearchJob[]; error?: string };
export function ableAgents(job: ResearchJob, agents: AgentLike[]): string[];
export function clock(date?: Date): { today: string; minutes: number; weekday: number };
export function scheduleWords(routine: ResearchJob): string;
export function namesWords(names: string[]): string;
export function blockedReason(routine: ResearchJob, agents: AgentLike[], conversations: ConversationLike[]): string;
export function dueRoutines(
  routines: ResearchJob[],
  now: { today: string; startId: string; agents: AgentLike[]; conversations: ConversationLike[]; minutes?: number; weekday?: number },
): ResearchJob[];
export function markRun(routines: ResearchJob[], id: string, at: { today: string; startId: string; now: number; event?: string }): ResearchJob[];
export function lastRunWords(routine: ResearchJob, today: string): string;
