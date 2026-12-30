import { command } from "../backend";

export type Way = "off" | "text" | "model";
export interface Choice { way: Way; draft: string; ahead: number }
export interface Speed { fresh: number; repeated: number; guessed: number; right: number; at_ms: number }
export interface Draft { path: string; name: string; bytes: number; misfit: string | null }
export interface Model {
  id: string; name: string; why_not: string | null; server: string; model: string; text: boolean; second: boolean; remote: boolean;
  choice: Choice; running: Choice | null; drafts: Draft[]; speeds: Partial<Record<Way, Speed>>; on: boolean;
}

// The browser demo has no servers. Its speeds are invented.
const none = { server: "", model: "", text: false, second: false, remote: false, choice: { way: "off", draft: "", ahead: 0 } as Choice, running: null, drafts: [], speeds: {}, on: false };
let main: Model = {
  id: "coder", name: "Coder 32B", why_not: null, server: "/home/you/llama.cpp/llama-server", model: "/home/you/models/coder-32b.gguf", text: true, second: true, remote: true, on: true,
  choice: { way: "off", draft: "", ahead: 8 }, running: { way: "off", draft: "", ahead: 8 }, speeds: { off: { fresh: 21.4, repeated: 21.1, guessed: 0, right: 0, at_ms: Date.now() } },
  drafts: [{ path: "/home/you/models/coder-1b.gguf", name: "Coder 1B", bytes: 986_000_000, misfit: null }, { path: "/home/you/models/other-1b.gguf", name: "Other 1B", bytes: 1_100_000_000, misfit: "It knows another set of words." }],
};
const SPEEDS: Record<Way, Speed> = { off: { fresh: 21.4, repeated: 21.1, guessed: 0, right: 0, at_ms: 0 }, text: { fresh: 21.2, repeated: 48.7, guessed: 160, right: 121, at_ms: 0 }, model: { fresh: 30.9, repeated: 39.5, guessed: 288, right: 212, at_ms: 0 } };

export const view = command<object, Model[]>("speculation_view", () => [main,
  { ...none, id: "writer", name: "Writer 8B", why_not: "Ollama starts this model by itself, and Consilium has no setting there that it could use for this." }]);
export const choose = command<{ id: string; way: Way; draft: string; ahead: number }, void>("speculation_choose", ({ way, draft, ahead }) => { main = { ...main, choice: { way, draft: way === "model" ? draft : "", ahead } }; });
export const measure = command<{ id: string }, Speed>("speculation_measure", () => {
  const way = main.running?.way ?? "off", speed = { ...SPEEDS[way], at_ms: Date.now() };
  main = { ...main, speeds: { ...main.speeds, [way]: speed } };
  return speed;
});
/** Stands in for the model's own on and off in the demo. */
export const demoRestart = () => { main = { ...main, running: main.choice, on: true }; };
