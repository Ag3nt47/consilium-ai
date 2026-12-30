import { command } from "../backend";

export interface FileState { id: number; ts: number; by: string; files: string[]; count: number; same: number }
export interface BreakerView { states: FileState[]; tripped: { ts: number; why: string; files: string[] } | null }

// Invented for the browser demo: two AIs that undo each other's change.
const at = (minutes: number) => Date.now() - minutes * 60_000;
let demo: BreakerView = {
  tripped: { ts: at(2), why: "the project's files are as they were 2 times before", files: ["src/store.ts"] },
  states: [
    { id: 0, ts: at(14), by: "claude", files: [], count: 0, same: 3 },
    { id: 1, ts: at(11), by: "gpt", files: ["src/store.ts"], count: 1, same: 2 },
    { id: 2, ts: at(8), by: "claude", files: ["src/store.ts"], count: 1, same: 3 },
    { id: 3, ts: at(5), by: "gpt", files: ["src/store.ts"], count: 1, same: 2 },
    { id: 4, ts: at(2), by: "claude", files: ["src/store.ts"], count: 1, same: 3 },
  ],
};

export const breakerView = command<{ conversation: string }, BreakerView>("oscillation_view", () => demo);
export const goBack = command<{ conversation: string; id: number }, { restored: string[]; kept: string[] }>("oscillation_back", () => {
  demo = { ...demo, states: [...demo.states, { id: demo.states.length, ts: Date.now(), by: "you", files: ["src/store.ts"], count: 1, same: 1 }] };
  return { restored: ["src/store.ts"], kept: [] };
});
