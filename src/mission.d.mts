export type MissionProof =
  | { kind: "command"; command: string }
  | { kind: "file"; path: string; changed: boolean }
  | { kind: "stated"; text: string }
  | { kind: "missing"; why: string };
export interface MissionChange { path: string; how: "added" | "changed" | "deleted"; added: number | null; removed: number | null }
export interface MissionReport {
  by: string | null;
  took_ms: number;
  tokens: number;
  conditions: { text: string; proof: MissionProof }[];
  files: number;
  added: number;
  removed: number;
  changes: MissionChange[];
  commits: string[] | null;
  checks: string;
  commands: number;
  commands_failed: number;
  gaps: string[];
}
export interface MissionUndone { restored: string[]; kept: string[] }
export interface Mission {
  id: string;
  goal: string;
  done_when: string[];
  state: "working" | "finished" | "gaps" | "stopped";
  started: number;
  ended: number | null;
  tries: number;
  report: MissionReport | null;
  undone: MissionUndone | null;
  can_undo: boolean;
  no_undo: string | null;
}
export type MissionTone = "good" | "warn" | "bad" | "live" | "muted";
export function conditionsOf(text: string): string[];
export function missionStatus(mission: Mission, now?: { busy?: boolean; waiting?: number }): { tone: MissionTone; text: string };
export function proofText(proof: MissionProof): { mark: string; tone: MissionTone; text: string };
export function tookText(ms: number): string;
export function undoQuestion(report: MissionReport): string;
export function undoneText(undone: MissionUndone): string;
