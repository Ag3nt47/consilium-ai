export type PerformanceMode = "eco" | "balanced" | "full";
export interface PerformanceState {
  /** Drives the costly polish: "eco" drops it. */
  readonly mode: PerformanceMode;
  /** True on hardware that should not animate at all. */
  readonly still: boolean;
  readonly since: number | null;
}
export interface PerformanceSample {
  percent: number;
  adaptive_mode: PerformanceMode;
  hardware_profile: string;
}
export const ECO_AFTER_MS: number;
export const ECO_CLEAR_MS: number;
export const ECO_LEAVE_PERCENT: number;
export const INITIAL_PERFORMANCE: PerformanceState;
export function nextPerformance(state: PerformanceState, sample: PerformanceSample | null | undefined, now: number): PerformanceState;
