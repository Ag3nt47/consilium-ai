import type { AgentInfo } from "./api";

/** Earliest reset time among exhausted AIs, in milliseconds since the epoch. */
export function nextAgentReadyAt(agents: AgentInfo[]): number | null;

/** Delay before rechecking exhausted AIs, including a small reset-boundary grace period. */
export function agentReadyRefreshDelay(readyAt: number | null, now?: number): number | null;
