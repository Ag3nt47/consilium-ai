import type { Conversation } from "./api";
import type { Mission } from "./mission.mjs";
export function sameProjectChats(list: Conversation[], current: string, workspace: string | null): Conversation[];
export function handoffDraft(mission: Mission): {
  goal: string; conditions: string; evidence: number[]; summary: string; fits: boolean;
} | null;
