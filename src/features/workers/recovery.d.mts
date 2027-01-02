import type { Job, Worker } from "./api";

export function workerCheckpoint(job?: Job): {
  settling: boolean;
  number: number | null;
  counted: number;
  mayHaveEdits: boolean;
} | null;
export function sameCheckpoint(before: Job, after?: Job): boolean;
export function workerSelection(workers: Worker[] | undefined, chosen: string | null): {
  worker: Worker | undefined;
  selected: string | null;
};
