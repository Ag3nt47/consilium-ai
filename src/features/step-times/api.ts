import { command } from "../backend";

export interface StepRow { name: string; count: number; mean_ms: number; p95_ms: number; most_ms: number; waited_ms: number; total_ms: number }
export interface StepReport { since: number; build: string; rows: StepRow[] }

// Invented, and the same every time.
let demoSteps: StepRow[] = [
  { name: "conversation_events", count: 1_284, mean_ms: 6.2, p95_ms: 16, most_ms: 211.4, waited_ms: 3.1, total_ms: 7_961 },
  { name: "git_changes_view", count: 96, mean_ms: 71.8, p95_ms: 128, most_ms: 402.7, waited_ms: 1.2, total_ms: 6_893 },
  { name: "tasks_list", count: 640, mean_ms: 1.4, p95_ms: 4, most_ms: 18.9, waited_ms: 2.2, total_ms: 896 },
];
export const stepsView = command<object, StepReport>("step_times_view", () => ({ since: Date.now() - 108_000_000, build: "The browser demo", rows: demoSteps }));
export const clearSteps = command<object, void>("step_times_clear", () => { demoSteps = []; });
