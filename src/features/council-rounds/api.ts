import { command } from "../backend";

export type Preset = "offline_only" | "draft_audit" | "consensus";
export interface Item { number: number; by: string; text: string; points: number }
export interface Round { id: string; what: "ideas" | "consensus" | "audit"; topic: string; agents: string[]; phase: "first" | "second" | "over"; since: number; items: Item[]; auditor: string | null; ended: string; agreed: boolean | null }
export interface View { preset: Preset | null; round: Round | null; over: Round[]; audited: number; passed: number }

// Invented for the browser demo.
const demo: View = {
  preset: null, round: null, audited: 7, passed: 5,
  over: [{ id: "one", what: "ideas", topic: "a greener street", agents: ["claude", "gpt"], phase: "over", since: Date.now() - 5_000_000, auditor: null, ended: "2 of 2 voted.", agreed: null,
    items: [{ number: 3, by: "gpt", text: "Share tools from one shed, so that nobody buys a drill for two holes.", points: 3 }, { number: 1, by: "claude", text: "Plant the strip along the kerb with what survives a dry summer.", points: 3 }, { number: 2, by: "gpt", text: "Paint the bins.", points: 0 }] }],
};
export const roundsView = command<{ conversation: string | null }, View>("council_rounds_view", () => ({ ...demo }));
export const startIdeas = command<{ conversation: string; topic: string; agents: string[] }, Round>("council_rounds_ideas", () => { throw new Error("The demo has no AI to ask. In the app the round starts here."); });
export const setPreset = command<{ conversation: string; preset: Preset | null }, void>("council_rounds_preset", ({ preset }) => { demo.preset = preset; });
export const stopRound = command<{ conversation: string }, void>("council_rounds_stop", () => { demo.round = null; });
