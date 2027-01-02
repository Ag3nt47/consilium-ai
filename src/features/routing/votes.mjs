// Puts a voter's figure into words.
import { amount, seconds } from "../measuring/figures.mjs";
import { showCost } from "../spend-limits/cost.mjs";

export const VOTERS = {
  right_answers: "Right answers", your_ratings: "Your ratings", cost: "What a task costs", speed: "How long it takes", plan_left: "What is left of the plan",
};
export const WHAT = { routing: "Routed", completion: "Completion check", handover: "Local hand-over", limit: "Limit", preset: "Shared work", check: "Check", mentor: "Mentor" };

export function voteValue({ voter, value, cost_unit }) {
  if (voter === "right_answers" || voter === "your_ratings") return `${Math.round(value * 100)}%`;
  if (voter === "plan_left") return `${Math.round(value)}% left`;
  if (voter === "speed") return seconds(value);
  if (!Number.isFinite(value) || value < 0) return "Not reported";
  if (cost_unit === "money") return `${showCost(value)} at saved prices`;
  if (cost_unit === "tokens") return `${amount(Math.round(value))} tokens`;
  // Older decisions kept only the number. Today's prices cannot recover the unit.
  return `${value} (unit not recorded)`;
}

/** A routing ballot that abstained sent the original message unchanged. */
export function selectedForDecision(decision) {
  if (!decision.conversation) return [];
  if (decision.what === "completion" || decision.what === "handover") return decision.agents;
  return decision.what === "routing" && decision.ballot?.decided ? decision.ballot.chosen : [];
}
