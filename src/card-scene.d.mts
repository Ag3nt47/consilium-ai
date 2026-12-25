import type { Widget, WidgetType } from "./genui.mjs";
import type { SceneMessage } from "./scene.mjs";

/** The SCENE_SPAWN a card becomes: one window, or none and a line of hypothesis. */
export type CardScene = Extract<SceneMessage, { type: "SCENE_SPAWN" }>;

export const COMPONENT_OF: Readonly<Partial<Record<WidgetType, string>>>;
export const NOT_CARRIED: Readonly<Partial<Record<WidgetType, string>>>;
export function sceneFromCard(card: Widget, options: { storylineId: string }): { ok: true; scene: CardScene } | { ok: false; error: string };
export function cardWindow(card: Widget): { ok: true } | { ok: false; reason: string };
export function cardStoryline(cardId: string): string;
export function cardAnswer(
  message: Record<string, unknown>,
  context: { conversation: string; storylineId: string; card: Widget },
): { ok: true; action: string; payload: Record<string, unknown> } | { ok: false; reason: string };
