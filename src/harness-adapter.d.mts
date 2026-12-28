import type { AgentInfo } from "./api";
import type { Harness } from "./council-harnesses";

export function eligibleHarnessAgents(
  agents: AgentInfo[],
  options?: { exhaustedIds?: Iterable<string>; offHereIds?: Iterable<string> },
): AgentInfo[];

export function connectAgentToHarnesses(
  saved: Harness[],
  targets: Harness[],
  agentId: string,
): Harness[];

export function harnessPilotNote(runner: AgentInfo | undefined): string;
