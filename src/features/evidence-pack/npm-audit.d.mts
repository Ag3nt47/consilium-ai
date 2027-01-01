export interface Inventory {
  packages: [string, string][];
  other: number;
  omitted: number;
}
export interface ComparisonRow {
  name: string;
  version: string | null;
  inPack: string;
  status: "match" | "different" | "name" | "absent";
}
export interface Comparison {
  rows: ComparisonRow[];
  listed: number;
  matches: number;
  other: number;
  omitted: number;
  unresolved: number;
  skipped: number;
  records: number;
  withLock: boolean;
}
export function readLocalJson(file: File, kind: "audit" | "lock"): Promise<unknown>;
export function compareAudit(inventory: Inventory, report: unknown, lock?: unknown): Comparison;
