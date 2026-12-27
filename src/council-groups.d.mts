interface CouncilGroupMember {
  local_model?: boolean;
  local_power?: "on" | "off" | "starting" | null;
}

/** Cloud AIs first, then local AIs; `ordered` is the order the cards are drawn in. */
export function councilGroups<T extends CouncilGroupMember>(members: readonly T[]): { cloud: T[]; local: T[]; ordered: T[] };

/** What the Local AIs divider's Turn on and Turn off buttons can do right now. */
export function localPowerSwitches(
  local: readonly CouncilGroupMember[],
  pending: "on" | "off" | null,
): { total: number; on: number; starting: number; canTurnOn: boolean; canTurnOff: boolean; status: string };
