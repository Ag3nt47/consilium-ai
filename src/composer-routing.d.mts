export function composerTargetIds(
  memberIds: readonly string[],
  selectedIds: readonly string[],
  controlsVisible: boolean,
  exhaustedIds?: readonly string[],
  forcedOffIds?: readonly string[],
): string[];
export function isFullCouncilSelection(
  memberIds: readonly string[],
  selectedIds: readonly string[],
  autoOff: ReadonlySet<string>,
  autoLocalOff: ReadonlySet<string>,
): boolean;
export function composerRoundCount(controlsVisible: boolean, discuss: boolean, rounds: number): number;
