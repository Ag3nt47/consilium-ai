interface CouncilGroupMember {
  id?: string;
  local_model?: boolean;
  member?: boolean;
  name?: string;
  ollama_tag?: string;
  red_team?: string;
  local_power?: "on" | "off" | "starting" | null;
}

type Archive = { red_team?: string; model: string; bytes: number; folder: string };
export type ArchiveCard = Archive & { name: string; red_team?: string; blue_team?: string };
export function councilGroups<T extends CouncilGroupMember>(members: readonly T[], archives?: readonly Archive[]): {
  cloud: T[]; local: T[]; redTeam: T[]; blueTeam: T[]; archived: ArchiveCard[]; ordered: T[];
};
export function switchBladeLocalModels<T extends CouncilGroupMember>(agents: readonly T[], archives: readonly Archive[], assigned?: string): T[];
export function redTeamLocalModels<T extends CouncilGroupMember>(agents: readonly T[], archives?: readonly Archive[]): T[];

/** What the Local AIs divider's Turn on and Turn off buttons can do right now. */
export function localPowerSwitches(
  local: readonly CouncilGroupMember[],
  pending: "on" | "off" | null,
): { total: number; on: number; starting: number; canTurnOn: boolean; canTurnOff: boolean; status: string };
