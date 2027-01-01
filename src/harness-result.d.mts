import type { LocalEvent } from "./local-command-receipt.mjs";
import type { SkillResult } from "./skill-result.mjs";

export interface AdapterForm {
  name: string;
  door: string;
  find: Record<string, { names: string[]; locations: string[] }>;
  hand_over: { args: string[] };
  result: string;
  windowed_on_windows?: boolean;
}

export function createHarnessReader(adapters: AdapterForm[]): (
  event: LocalEvent, source: LocalEvent | undefined,
  receipt: { eventId: string; blockIndex: number; outcome: string } | null,
  fence: { code: string; closed: boolean } | undefined, shell: string | null,
) => SkillResult | null;
