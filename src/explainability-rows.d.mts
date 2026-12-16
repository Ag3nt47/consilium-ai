export function explainabilityRow(
  task: string | null | undefined,
  percent: number | null | undefined,
  activity: { label?: string | null; detail?: string | null } | null | undefined,
  fallback: string,
): { label: string; colorLabel: string; percent: number | null; detail: string | undefined };export function cycleWindow<T>(rows: T[], start: number, cap?: number): T[];
