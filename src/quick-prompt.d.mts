export function receiveQuickPrompt(
  box: { get(): string; set(text: string): void; focus(): void } | null,
  note: { id: string; text: string } | null,
): string | null;
export function promptKey(event: KeyboardEvent): "add" | "cancel" | null;
