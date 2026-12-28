export interface CleanupStatus {
  version: 1;
  runId: string;
  state: "running" | "finished" | "failed";
  reason: "first" | "interval" | "low-disk" | "post-update" | "requested";
  drive: string | null;
  startedAt: number;
  finishedAt: number | null;
  freeBefore: number | null;
  freeAfter: number | null;
  reclaimedBytes: number | null;
  removedCount: number | null;
}
export interface CleanupNotice {
  id: string;
  state: CleanupStatus["state"];
  title: string;
  detail: string;
}
export function cleanupNotices(status: CleanupStatus | null, seen: string | null, openedAt: number, now: number): CleanupNotice[];
