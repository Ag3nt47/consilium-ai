import type { Widget, WidgetIndex } from "./genui.mjs";

/** What the card's router said about an answer, with a refusal's reason in words. */
export type CardDispatch = { ok: true } | { ok: false; reason: string };
/** Whether a card is on the HUD, which version is, and anything the card in the chat should say. */
export interface CardHudStatus { on: boolean; version: number; note: string }

export interface CardHud {
  show(conversation: string, card: Widget): { ok: true } | { ok: false; reason: string };
  sync(conversation: string, index: Pick<WidgetIndex, "latest" | "sources">): void;
  receive(frame: Record<string, unknown>): boolean;
  status(conversation: string, cardId: string): CardHudStatus;
  reset(): void;
}

export function createCardHud(options: {
  send: (message: object) => boolean;
  dispatch: (conversation: string, card: Widget, action: string, payload: Record<string, unknown>) => CardDispatch | Promise<CardDispatch>;
  captionsOnly?: (conversation: string) => boolean;
  onChange?: () => void;
}): CardHud;
