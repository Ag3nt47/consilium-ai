import { command } from "../backend";

export type Voter = "right_answers" | "your_ratings" | "cost" | "speed" | "plan_left";
export interface Vote { voter: Voter; weight: number; value: number; cost_unit?: "tokens" | "money"; points: number }
export interface Candidate { agent: string; score: number; votes: Vote[]; below_floor: boolean }
export interface Election { kind: string; weight: "light" | "normal" | "heavy"; candidates: Candidate[]; abstained: Voter[]; chosen: string[]; decided: boolean; why: string }
export interface Decision { ts: number; conversation: string; what: string; agents: string[]; why: string; ballot?: Election | null }

// Invented for the browser demo.
const vote = (voter: Voter, weight: number, value: number, points: number): Vote => ({
  voter, weight, value, points, ...(voter === "cost" ? { cost_unit: "tokens" as const } : {}),
});
const election = (kind: string, weight: Election["weight"], decided = true): Election => ({
  kind, weight, decided, chosen: decided ? ["claude"] : ["claude", "gpt"], abstained: decided ? ["your_ratings"] : ["right_answers", "your_ratings", "cost", "speed"],
  why: decided ? `A ${weight} request about ${kind} work: 71 of 100 points for the first, 29 for the best one left out.` : "Not every AI has 3 judged answers for this kind of work yet, so nobody was left out.",
  candidates: decided ? [
    { agent: "claude", score: 0.71, below_floor: false, votes: [vote("right_answers", 3, 0.88, 1), vote("cost", 2, 5900, 0), vote("speed", 1, 3400, 0), vote("plan_left", 1, 62, 1)] },
    { agent: "gpt", score: 0.29, below_floor: false, votes: [vote("right_answers", 3, 0.63, 0), vote("cost", 2, 4700, 1), vote("speed", 1, 2300, 1), vote("plan_left", 1, 41, 0)] },
  ] : [],
});
export const elections = command<{ targets: string[] }, Record<string, Election>>("ballot_view", () => ({ code: election("code", "normal"), data: election("data", "normal"), reason: election("reason", "normal"), writing: election("writing", "normal", false), general: election("general", "normal") }));
export const tryMessage = command<{ text: string; targets: string[] }, Election>("ballot_preview", ({ text }) => election(/code|bug|test/i.test(text) ? "code" : "general", text.length > 200 ? "normal" : "light"));
let demoDecisions: Decision[] = [
  { ts: Date.now() - 30_000, conversation: "demo", what: "completion", agents: ["gpt"], why: "The completion check prefers a flagship AI, then more remaining usage. Council order breaks ties." },
  { ts: Date.now() - 60_000, conversation: "demo", what: "handover", agents: ["claude"], why: "The local model needed help. Claude was the first eligible cloud member available." },
  { ts: Date.now() - 120_000, conversation: "demo", what: "routing", agents: ["claude"], why: election("code", "normal").why, ballot: election("code", "normal") },
  { ts: Date.now() - 900_000, conversation: "demo", what: "limit", agents: ["gpt"], why: "ChatGPT has used 1,204,000 tokens in 24 hours, and its limit is 1,200,000." },
  { ts: Date.now() - 3_900_000, conversation: "demo", what: "check", agents: ["claude"], why: "`npm test --silent` failed after Claude's work, so it went back, try 1." },
];
export const decisions = command<{ conversation: string | null }, Decision[]>("decisions_view", () => demoDecisions);
export const clearDecisions = command<object, void>("decisions_clear", () => { demoDecisions = []; });
