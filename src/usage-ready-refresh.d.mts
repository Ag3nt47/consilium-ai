import type { AgentInfo } from "./api";

export const MAX_WAIT_MS: number;
export const RESET_GRACE_MS: number;

/** Earliest reset time among exhausted AIs, in milliseconds since the epoch. */
export function nextAgentReadyAt(agents: AgentInfo[], after?: number): number | null;

/** Delay before rechecking exhausted AIs, including a small reset-boundary grace period. */
export function agentReadyRefreshDelay(readyAt: number | null, now?: number): number | null;

export function createAgentReadyScheduler(refresh: () => void | Promise<unknown>, options?: {
  now?: () => number;
  setTimer?: (fn: () => void, delay: number) => ReturnType<typeof setTimeout>;
  clearTimer?: (timer: ReturnType<typeof setTimeout>) => void;
}): {
  update(agents: Pick<AgentInfo, "id" | "member" | "benched_until" | "usage">[]): void;
  stop(): void;
};
