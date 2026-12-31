import type { Job } from "./api";

export type Latency = {
  agent: string; cold: number; warm: number;
  /** Medians in milliseconds, null while there is nothing to measure. */
  coldFirst: number | null; warmFirst: number | null; coldTook: number | null; warmTook: number | null;
};
export function median(values: readonly number[]): number | null;
export function latencies(jobs: readonly Pick<Job, "agent" | "steps">[]): Latency[];
