export interface Score { value: number; spread: number }
export interface Plan {
  goal: string; files: string[]; measure: string; reading: "score" | "time"; better: "lower" | "higher";
  rounds: number; children: number; agents: string[];
}
export interface Candidate {
  number: number; round: number; made: "start" | "changed" | "combined"; parents: number[]; by: string; idea: string; commit: string;
  score: Score | null; why: string | null;
}
export type RunState = "running" | "ready" | "no_gain" | "failed" | "stopped" | "merged";
export interface Run {
  id: string; conversation: string; project: string; base: string; plan: Plan; checks: string[]; state: RunState; started: number; ended: number | null;
  doing: string; why: string | null; candidates: Candidate[]; best: number | null; proof: [Score, Score] | null; commit: string | null; tokens: number;
}
export type Tone = "plain" | "good" | "busy" | "info" | "warn" | "bad" | "off";
export function runState(run: Pick<Run, "state">): { tone: Tone; text: string };
export function measured(score: Score | null, reading: Plan["reading"]): string;
export function gain(from: number, to: number, better: Plan["better"]): string;
export function tree(run: Pick<Run, "candidates" | "best" | "plan">): { nodes: { id: string; label: string; detail: string; tone: Tone }[]; edges: { from: string; to: string }[] };
export function planProblem(plan: Plan): string;
export function trialInputs(files: string[], measure: string, checks: string[]): string[];
