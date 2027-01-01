import type { Job } from "./api";

export function workerCheckpoint(job?: Job): {
  settling: boolean;
  number: number | null;
  counted: number;
  mayHaveEdits: boolean;
} | null;
export function sameCheckpoint(before: Job, after?: Job): boolean;
