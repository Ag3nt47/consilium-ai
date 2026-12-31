import { command } from "../backend";

export type Ballot = { node: string; agent: string; choice: number | null; why: string; at: number };
export type Outcome = { state: "open" } | { state: "undecided" } | { state: "decided"; choice: number; votes: number };
export type Vote = {
  id: string; question: string; options: string[]; asked_at: number; closes_at: number; asked: { node: string; name: string }[];
  ballots: Ballot[]; needed: number; outcome: Outcome;
};
export type VotesView = { here: string; voter: string | null; computers: { node: string; name: string; ready: boolean }[]; votes: Vote[] };

// Invented for the browser demo. No AI is asked, so a vote started there stays open.
const now = Date.now();
const names = [{ node: "", name: "travel-laptop" }, { node: "demo-studio", name: "studio-desktop" }, { node: "demo-office", name: "office-mini" }];
let votes: Vote[] = [
  {
    id: "demo-1", question: "Which store should keep the search index?", options: ["One file per conversation", "One shared database"], asked_at: now - 240_000, closes_at: now + 60_000, asked: names, needed: 2,
    ballots: [{ node: "", agent: "claude", choice: 1, why: "One place to repair and to back up.", at: now - 200_000 }, { node: "demo-office", agent: "gpt", choice: 1, why: "Queries across conversations stay simple.", at: now - 190_000 }],
    outcome: { state: "decided", choice: 1, votes: 2 },
  },
  {
    id: "demo-2", question: "Is the draft ready to show?", options: ["Yes", "Not yet"], asked_at: now - 86_400_000, closes_at: now - 86_100_000, asked: names, needed: 2,
    ballots: [{ node: "", agent: "claude", choice: 0, why: "Every open point has an answer.", at: now - 86_350_000 }, { node: "demo-studio", agent: "gpt", choice: 1, why: "The second chapter has no source.", at: now - 86_340_000 }, { node: "demo-office", agent: "", choice: null, why: "No AI can answer on that computer right now.", at: now - 86_330_000 }],
    outcome: { state: "undecided" },
  },
];
export const votesView = command<object, VotesView>("fleet_votes_view", () => ({
  here: "travel-laptop", voter: "Claude", votes,
  computers: [{ node: "demo-studio", name: "studio-desktop", ready: true }, { node: "demo-office", name: "office-mini", ready: true }, { node: "demo-old", name: "old-tower", ready: false }],
}));
export const startVote = command<{ question: string; options: string[]; nodes: string[]; conversation: string | null }, string>("fleet_votes_start", ({ question, options, nodes }) => {
  const id = `demo-${votes.length + 1}`, asked = names.filter((one) => !one.node || nodes.includes(one.node));
  votes = [{ id, question, options, asked_at: Date.now(), closes_at: Date.now() + 300_000, asked, ballots: [], needed: Math.floor(asked.length / 2) + 1, outcome: { state: "open" } }, ...votes];
  return id;
});
