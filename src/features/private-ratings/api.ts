import { command } from "../backend";

export const REASONS: Record<string, string> = { wrong: "Wrong", incomplete: "Incomplete", unclear: "Unclear", too_long: "Too long", ignored_request: "Not what I asked" };
export interface Shown { event: string; ts: number; agent: string; preview: string; good: boolean | null; reason: string | null }
export interface Tally { good: number; of: number }
export interface View { answers: Shown[]; tallies: Record<string, Record<string, Tally>> }
export interface Blind { key: string; request: string; first: string; second: string }
export interface Unveiled { first: string; second: string }

// Invented for the browser demo.
const demo: View = {
  answers: [
    { event: "r1", ts: Date.now() - 200_000, agent: "claude", preview: "The reader drops the last row when the file does not end with a line break.", good: true, reason: null },
    { event: "r2", ts: Date.now() - 260_000, agent: "gpt", preview: "Here is a script that rewrites the whole module.", good: null, reason: null },
  ],
  tallies: { code: { claude: { good: 9, of: 11 }, gpt: { good: 6, of: 10 } }, writing: { gpt: { good: 5, of: 5 } }, general: { claude: { good: 10, of: 13 }, gpt: { good: 12, of: 17 } } },
};
let judged = false;
export const ratings = command<{ conversation: string | null }, View>("ratings_view", () => structuredClone(demo));
export const rate = command<{ conversation: string; event: string; good: boolean | null; reason: string | null }, void>("ratings_rate", ({ event, good, reason }) => {
  demo.answers = demo.answers.map((one) => (one.event === event ? { ...one, good, reason } : one));
});
export const clearRatings = command<object, void>("ratings_clear", () => { demo.tallies = {}; demo.answers = demo.answers.map((one) => ({ ...one, good: null, reason: null })); });
export const nextPair = command<object, Blind | null>("evals_pair", () => (judged ? null : {
  key: "demo", request: "Write two sentences that invite the neighbours to a repair day.",
  first: "Bring what is broken and we fix it together. Coffee is on us, Saturday from ten.", second: "You are invited to an event at which items may be repaired. Attendance is free of charge.",
}));
export const judgePair = command<{ key: string; choice: "first" | "second" | "same" }, Unveiled>("ratings_judge", () => { judged = true; return { first: "claude", second: "gpt" }; });
