import type { Decision, Vote, Voter } from "./api";
export const VOTERS: Record<Voter, string>;
export const WHAT: Record<string, string>;
export function voteValue(vote: Pick<Vote, "voter" | "value" | "cost_unit">): string;
export function selectedForDecision(decision: Decision): string[];
