export interface ServiceSelection {
  url: string;
  local: boolean;
  preset: number;
}

export interface NextServiceSelection extends ServiceSelection {
  changed: boolean;
}

export declare function nextServiceSelection(
  previous: ServiceSelection,
  address: string,
  local: boolean,
  presetOverride?: number | null,
): NextServiceSelection;
export declare function scanIsCurrent(scan: number, currentScan: number): boolean;
