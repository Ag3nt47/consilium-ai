export interface NightSettings {
  on: boolean;
  from: number;
  until: number;
  jobs: number;
  tokens: number;
  minutes: number;
  /** Jobs at work at the same time. */
  abreast: number;
  from_list: boolean;
  look: boolean;
  finish: "keep" | "merge";
  commands: boolean;
}
export interface NightJob {
  id: string;
  title: string;
  detail: string;
  done_when: string[];
  project: string;
  source: "you" | "list" | "look";
  list_file: string | null;
  state: "waiting" | "working" | "reviewing" | "needs_you" | "ready" | "merged" | "set_aside";
  added: number;
  started: number | null;
  ended: number | null;
  tries: number;
  conversation: string | null;
  copy: string | null;
  base?: string | null;
  commit?: string | null;
  review: { by: string; passed: boolean; said: string } | null;
  /** The AIs that worked on it, in the order they began. */
  who?: string[];
  why: string | null;
  files: number;
  checks: string | null;
  tokens: number;
}
export interface NightShift {
  settings: NightSettings;
  home: string | null;
  project: string | null;
  jobs: NightJob[];
  shift: { started: number; until: number | null; ended: number | null; why: string | null; done: number; set_aside: number; tokens: number } | null;
  running: boolean;
  waiting_for: string | null;
  /** For a finished job, by its id: the others that change the same files. */
  overlaps: Record<string, { title: string; files: string[] }[]>;
  lessons: { at: number; project: string; job: string; text: string }[];
}
export interface NightItem { key: string; title: string; detail: string; file: string; not_alone: string | null }
export type NightAction = "merge" | "retry" | "remove";
export function clockNow(now?: Date): number;
export function timeText(minutes: number): string;
export function minutesOf(text: string): number | null;
export function jobStatus(job: NightJob): { text: string; tone: string };
export function jobProof(job: NightJob, nameOf: (id: string) => string): string;
export function folderText(path: string): string;
export function hasChanges(job: NightJob): boolean;
export function jobActions(job: NightJob): NightAction[];
export function removeQuestion(job: NightJob): string | null;
export function shiftText(view: NightShift): string;
export function shiftButton(view: NightShift | null): string | null;
export function progress(jobs: NightJob[]): { now: number; jobs: number; before: number | null } | null;
export function overlapText(other: { title: string; files: string[] }): string;
