type Offer = { id: string; text: string };
export function quickPromptOffer(previous: Offer | null, text: string, makeId?: () => string): Offer;
export function createQuickPromptReceiver(limit?: number): (
  box: { get(): string; set(text: string): void; focus(): void } | null,
  note: Offer | null,
) => string | null;
export function promptKey(event: KeyboardEvent): "add" | "cancel" | null;
