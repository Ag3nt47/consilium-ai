export function explainabilityRow(
  task: string | null | undefined,
  percent: number | null | undefined,
  activity: { label?: string | null; detail?: string | null } | null | undefined,
  fallback: string,
): { label: string; colorLabel: string; percent: number | null; detail: string | undefined };
export function cycleWindow<T>(rows: T[], start: number, cap?: number): T[];
export const EXPLAINABILITY_MAX_FEED_ROWS: number;
export function explainabilityDescription(row: { label: string; detail?: string | undefined }): string;
export interface ExplainabilityFeedState<T> {
  entries: Array<T & { entryKey: string; description: string }>;
  seq: number;
}
export function createExplainabilityFeed<T>(): ExplainabilityFeedState<T>;
export function nextExplainabilityFeed<
  T extends {
    key: string;
    name: string;
    nameColor: string;
    kind: string;
    label: string;
    colorLabel: string;
    percent: number | null;
    detail?: string | undefined;
    group?: { color: string };
  },
>(
  state: ExplainabilityFeedState<T>,
  rows: T[],
  active: boolean,
  maxRows?: number,
): ExplainabilityFeedState<T>;
