import { command } from "../backend";
import type { FreezeAction, FreezeDone, LiveRun } from "./runs.mjs";

// Invented for the browser demo: two AIs at work, a command box, and one that has finished.
const now = Date.now();
let demoOff: string[] = [];
let demoRuns: LiveRun[] = [
  { id: 1, conversation: "demo", agent: "claude", what: "turn", started: now - 84_000, ended: null, program: true, command: "cargo test --locked --lib store", lines: [
    { n: 1, from: "command", text: "git status --short" }, { n: 2, from: "out", text: " M src/store.rs" }, { n: 3, from: "command", text: "cargo test --locked --lib store" },
    { n: 4, from: "out", text: "running 42 tests" }, { n: 5, from: "out", text: "test store::tests::a_note_survives_a_restart ... ok" }, { n: 6, from: "err", text: "warning: unused variable: `path`" } ] },
  { id: 2, conversation: "demo", agent: "gpt", what: "turn", started: now - 21_000, ended: null, program: true, command: null, lines: [] },
  { id: 3, conversation: "demo", agent: "gpt", what: "box", started: now - 6_000, ended: null, program: true, command: "npm run build", lines: [
    { n: 1, from: "command", text: "npm run build" }, { n: 2, from: "out", text: "vite building for production..." }, { n: 3, from: "out", text: "transforming (212) src/App.tsx" } ] },
  { id: 4, conversation: "demo", agent: "gemini", what: "turn", started: now - 400_000, ended: now - 240_000, program: false, command: null, lines: [
    { n: 1, from: "command", text: "deploy --token [secret removed]" }, { n: 2, from: "err", text: "error: no such host" } ] },
  { id: 5, conversation: "demo", agent: "claude", what: "beside", started: now - 130_000, ended: null, program: true, command: null, lines: [] },
];

/** The runs of a conversation, or of all with null. In the demo they belong to whatever is open. */
export const liveRuns = command<{ conversation: string | null; lines: boolean }, LiveRun[]>("live_runs_view", ({ lines }) => demoRuns.map((run) => (lines ? run : { ...run, lines: [] })));
export const stillOff = command<{ conversation: string }, { off: string[]; held: boolean }>("freeze_still", () => ({ off: demoOff, held: false }));
export const freeze = command<{ conversation: string | null; agent: string | null; run: number | null; action: FreezeAction }, FreezeDone>("freeze_act", ({ agent, run, action }) => {
  const hit = (one: LiveRun) => one.ended === null && (run === null || one.id === run) && (agent === null || (one.agent === agent && one.what === "turn"));
  const ended = demoRuns.filter(hit).length;
  if (action === "restart") demoRuns = demoRuns.map((one) => (hit(one) ? { ...one, started: Date.now(), command: null } : one));
  else demoRuns = demoRuns.map((one) => (hit(one) ? { ...one, ended: Date.now(), command: null } : one));
  if (agent) demoOff = action === "kill" ? [...new Set([...demoOff, agent])] : demoOff.filter((id) => id !== agent);
  return { ended, forced: 0, asked_again: action === "restart" ? ended : 0, elsewhere: 0 };
});
