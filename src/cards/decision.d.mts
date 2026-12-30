import type { CardKind, DecisionData } from "./index.mjs";
export function ranked(data: DecisionData, weights?: Record<string, number>): { option: DecisionData["options"][number]; score: number }[];
export const decision: CardKind;
