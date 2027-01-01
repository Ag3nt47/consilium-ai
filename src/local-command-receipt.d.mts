export interface LocalEvent {
  id: string; seq: number; conversation: string; kind: string; sender: string; text: string;
  trigger?: string | null; via?: string | null; source_event?: string | null;
}

export interface LocalReceipt {
  blockIndex: number; who: string; status: string; elapsed: string; raw: string; success: boolean;
}
export function localCommandReceipt(event: LocalEvent, source?: LocalEvent): LocalReceipt | null;
