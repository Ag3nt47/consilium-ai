export function openInParts<Event>(options: {
  readPart(before: number | null): Promise<{ events: Event[]; earlier: number | null }>;
  readAll(): Promise<Event[]>;
  first(events: Event[]): void;
  rest(events: Event[]): void;
  wanted(): boolean;
  pause?(): Promise<unknown>;
}): Promise<void>;
export function addedBefore(before: readonly { id: string }[], after: readonly { id: string }[]): number;
