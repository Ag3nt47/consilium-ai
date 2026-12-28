interface CouncilGroupMember {
  local_model?: boolean;
  name?: string;
  ollama_tag?: string;
  red_team?: string;
  local_power?: "on" | "off" | "starting" | null;
}

export interface RedTeamCard {
  id: string;
  name: string;
  kind?: "harness";
  priority?: number;
  shortName?: string;
  source?: string;
  sizeGiB?: number;
}
export const redTeamCards: readonly RedTeamCard[];
export function redTeamCard(model: string): RedTeamCard | undefined;
type Archive = { model: string; bytes: number; folder: string };
export type ArchiveCard = Archive & { name: string; red_team?: string };
export function councilGroups<T extends CouncilGroupMember>(members: readonly T[], archives?: readonly Archive[]): {
  cloud: T[]; local: T[]; redTeam: T[]; archived: ArchiveCard[]; ordered: T[];
};
export function redTeamCatalogue<T extends CouncilGroupMember & { member: boolean }>(
  agents: readonly T[], archives?: readonly ArchiveCard[],
): {
  locals: T[];
  models: { card: RedTeamCard; member?: T; configuredMatch?: T; archive?: ArchiveCard }[];
};

/** What the Local AIs divider's Turn on and Turn off buttons can do right now. */
export function localPowerSwitches(
  local: readonly CouncilGroupMember[],
  pending: "on" | "off" | null,
): { total: number; on: number; starting: number; canTurnOn: boolean; canTurnOff: boolean; status: string };
