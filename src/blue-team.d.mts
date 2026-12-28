import type { AgentInfo, ScoutCandidate, api } from "./api";
import type { BlueModel } from "./blue-models.mjs";

type Archives = readonly { model: string }[];
export function blueSpecialist(tag?: string | null): BlueModel | undefined;
export function bluePilots(agents: readonly AgentInfo[], archives?: Archives): AgentInfo[];
export function blueReady(agent: AgentInfo): boolean;
export function bluePrompt(focus: string): string;
export function canAddBlue(item: ScoutCandidate, archives?: Archives): boolean;
export function blueSetupTag(card: BlueModel): string;
export function addBlueSpecialist(
  client: Pick<typeof api, "scoutLocalModels" | "archivedModels" | "agents" | "addCustomAi" | "setMember">,
  candidate: ScoutCandidate,
): Promise<void>;
