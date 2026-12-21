import type { ProcessInventory, ProcessInventoryRow, ProcessStopResult, ProcessPolicyResult } from "./api";

export type ProcessDisplayRow = ProcessInventoryRow & { recent_cpu_percent: number | null };

export function processIoRate(bytes: number | null, intervalMs: number | null): number | null;
export function processStatusLabel(status: string | null): string;
export function processStopStatus(result: ProcessStopResult): string;
export function processPolicyStatus(result: ProcessPolicyResult): string;
export function createProcessInventoryReader(read: () => Promise<ProcessInventory>): () => Promise<ProcessInventory>;
export function createProcessInventoryReader<Host>(read: (host: Host) => Promise<ProcessInventory>): (host: Host) => Promise<ProcessInventory>;
export function rememberProcessSample(previous: ProcessInventory[], sample: ProcessInventory): ProcessInventory[];
export function processRowsWithRecentCpu(samples: readonly ProcessInventory[]): ProcessDisplayRow[];
export function selectProcessRows<T extends ProcessInventoryRow>(
  rows: readonly T[],
  query: string,
  key: keyof T,
  direction: "asc" | "desc",
): T[];
