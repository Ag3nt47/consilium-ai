export function gib(value: number): string;
type SplitHeadroom = { name: string; remainingGiB: number }[];
export function splitHeadroomText(headroom?: SplitHeadroom): string;
export function modelFit(
  devices: { name: string; memory: string | number }[],
  bits: number,
  overhead: string | number,
  customWeights?: string | number,
  preferSplit?: boolean,
  distribution?: "balanced" | "capacity",
): { name: string; weights: number; fit: string; allocation?: { name: string; allocated: number }[]; splitHeadroom?: SplitHeadroom }[];

export function ollamaPrecisionFit(
  model: { size: number; details?: { parameter_size: string; quantization_level: string } | null },
  devices: { name: string; memory: string | number }[],
  overhead: string | number,
  preferSplit?: boolean,
  distribution?: "balanced" | "capacity",
): { parameters: string; rows: ReturnType<typeof modelFit> } | undefined;

export function equalSplitMemoryGiB(weights: number, count: number, overhead: number | string): number;

export function weightBudgets(
  devices: { name: string; memory: string | number }[],
  overhead: string | number,
): { name: string; capacity: number }[];

export function ggufShardError(names: string[]): string | undefined;
