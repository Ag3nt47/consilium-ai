export interface ComputerControlFence {
  lang: string;
  code: string;
  closed: boolean;
}

export interface ComputerControlEvent {
  id: string;
  seq: number;
  sender: string;
  kind: string;
  text: string;
  via?: string | null;
  source_event?: string | null;
}

export interface ComputerControlLabel {
  title: string;
  detail: string;
}

export function isComputerControl(fence: ComputerControlFence | null | undefined): boolean;
export function isLocalControlRequest(event: ComputerControlEvent): boolean;
export function parseComputerControl(code: string): Record<string, unknown> | null;
export function computerControlLabel(code: string): ComputerControlLabel;
export function computerControlRef(eventId: string, index: number): string;
export function deniedComputerControl(who: string, eventId: string, index: number): string;
export function handledComputerControls(events: ComputerControlEvent[]): Map<string, "allowed" | "denied">;
export function pendingComputerControls(
  events: ComputerControlEvent[],
  handled: Map<string, "allowed" | "denied">,
  afterSeq: number | null,
): string[];
