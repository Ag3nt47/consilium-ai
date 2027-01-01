import { command } from "../backend";

export type Status = "queued" | "running" | "paused" | "needs_you" | "done" | "stopped";
export type End = "working" | "done" | "failed" | "stalled" | "cut_off";
export type Try = { at: number; warm: boolean; end: End; first_ms: number | null; took_ms: number | null };
export type Job = {
  id: string; title: string; agent: string; conversation: string; folder: string; access: "read" | "edit";
  steps: { text: string; result: string | null; tries: Try[]; counted: number }[];
  status: Status; note: string; stall_minutes: number; after_restart: boolean; created_at: number; since?: number; not_before: number;
  beat_at: number | null; doing: string | null; checkpoint?: string | null;
};
export type Worker = { id: string; name: string; keeps_sessions: boolean; may_read: boolean; may_edit: boolean };
export type WorkersView = { jobs: Job[]; damaged: number; workers: Worker[]; tries: number };
export type NewJob = { title: string; agent: string; conversation: string; steps: string[]; edit: boolean; stall_minutes: number; after_restart: boolean };
export type Act = "pause" | "go_on" | "stop" | "delete";

// Invented for the browser demo. No AI works there, so what is started waits in the list.
const now = Date.now(), minute = 60_000;
const once = (ago: number, warm: boolean, first_ms: number, took_ms: number): Try[] => [{ at: now - ago * minute, warm, end: "done", first_ms, took_ms }];
let jobs: Job[] = [
  {
    id: "demo-running", title: "Describe every public function", agent: "claude", conversation: "demo", folder: "example-project", access: "edit", status: "running", note: "",
    stall_minutes: 10, after_restart: true, created_at: now - 9 * minute, not_before: 0, beat_at: now - 4_000, doing: "Editing a file",
    steps: [
      { text: "List the public functions that have no description.", result: "31 functions in 6 files have none. The longest list is in the parser.", tries: once(9, false, 6_800, 74_000), counted: 1 },
      { text: "Describe those in the parser.", result: "Described 14 functions.", tries: [{ at: now - 7 * minute, warm: true, end: "stalled", first_ms: 2_100, took_ms: 61_000 }, ...once(5, false, 6_400, 118_000)], counted: 2 },
      { text: "Describe the others.", result: null, tries: [{ at: now - minute, warm: true, end: "working", first_ms: null, took_ms: null }], counted: 1 },
    ],
  },
  {
    id: "demo-asks", title: "Sort the old notes", agent: "gpt", conversation: "demo", folder: "example-project", access: "read", status: "needs_you", note: "Step 2: Which of the two folders is the archive?",
    stall_minutes: 5, after_restart: false, created_at: now - 50 * minute, not_before: 0, beat_at: null, doing: null,
    steps: [
      { text: "List the notes older than a year.", result: "There are 42 of them, in two folders.", tries: once(50, false, 5_900, 31_000), counted: 1 },
      { text: "Say which of them can go to the archive.", result: null, tries: once(49, true, 1_900, 9_000), counted: 1 },
    ],
  },
];
export const workersView = command<object, WorkersView>("workers_view", () => ({
  jobs, damaged: 0, tries: 3,
  workers: [{ id: "claude", name: "Claude", keeps_sessions: true, may_read: true, may_edit: true }, { id: "gpt", name: "GPT", keeps_sessions: true, may_read: true, may_edit: false }, { id: "gemini", name: "Gemini", keeps_sessions: false, may_read: false, may_edit: false }],
}));
export const startJob = command<{ job: NewJob }, string>("workers_start", ({ job }) => {
  const id = `demo-${jobs.length + 1}`;
  jobs = [{
    id, title: job.title || job.steps[0], agent: job.agent, conversation: job.conversation, folder: "example-project", access: job.edit ? "edit" : "read", status: "queued", note: "This is the demo: no AI starts here.",
    stall_minutes: job.stall_minutes, after_restart: job.after_restart, created_at: Date.now(), not_before: 0, beat_at: null, doing: null, steps: job.steps.map((text) => ({ text, result: null, tries: [], counted: 0 })),
  }, ...jobs];
  return id;
});
export const actOnJob = command<{ id: string; act: Act; answer: string | null; checkpoint: string | null }, void>("workers_act", ({ id, act }) => {
  const status: Record<Exclude<Act, "delete">, Status> = { pause: "paused", go_on: "queued", stop: "stopped" };
  jobs = act === "delete" ? jobs.filter((job) => job.id !== id) : jobs.map((job) => (job.id === id ? { ...job, status: status[act], note: act === "pause" ? "You paused it." : act === "stop" ? "You stopped it." : "", beat_at: null, doing: null } : job));
});
