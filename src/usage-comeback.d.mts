import type { AgentInfo } from "./api";
export const MAX_WAIT_MS: number;
export const GRACE_MS: number;
export function nextComeback(agents: Pick<AgentInfo, "benched_until" | "usage">[], now?: number): number | null;
export function comebackDelay(agents: Pick<AgentInfo, "benched_until" | "usage">[], now?: number): number | null;
