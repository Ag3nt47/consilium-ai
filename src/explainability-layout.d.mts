export const EXPLAINABILITY_BASELINE_HEIGHT: number;
export const EXPLAINABILITY_SETTLE_MS: number;
export const EXPLAINABILITY_WIDTH_TOLERANCE: number;

export interface SlotFloorState {
  floor: number;
  width: number;
}

export function createSlotFloorState(): SlotFloorState;

export function nextSlotFloor(
  state: SlotFloorState,
  sample: { active: boolean; contentHeight: number; width: number },
): SlotFloorState;

export function slotMinBlockSize(floor: number): string;

export function observeExplainabilitySlot(
  element: HTMLElement,
  apply: () => void,
): () => void;
