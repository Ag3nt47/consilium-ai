export interface RequestTrayExpansionState {
  open: boolean;
  collapsed: boolean;
  hover: boolean;
  focus: boolean;
}

export interface RequestTrayExpansionController {
  snapshot(): RequestTrayExpansionState;
  reset(collapsed: boolean): void;
  move(inside: boolean): void;
  focus(inside: boolean): void;
  toggle(): void;
  blocksAction(): boolean;
  stop(): void;
}

export const REQUEST_TRAY_HOVER_OPEN_MS: number;
export const REQUEST_TRAY_HOVER_CLOSE_MS: number;
export const REQUEST_TRAY_ACTION_GUARD_MS: number;
export function requestTrayExpansionState(collapsed: boolean): RequestTrayExpansionState;
export function createRequestTrayExpansion(host: {
  collapsed: boolean;
  changed(state: RequestTrayExpansionState): void;
  later(run: () => void, ms: number): unknown;
  cancel(timer: unknown): void;
  now(): number;
}): RequestTrayExpansionController;
