import type { ChatEvent } from "./api";

/** Per human message id: the AIs answering it now and the AIs it is waiting for. */
export function taskOwnership(
  events: readonly ChatEvent[],
  working: readonly string[],
): Map<string, { working: string[]; queued: string[] }>;
