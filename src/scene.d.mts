export type SceneMessage =
  | { type: "SCENE_SPAWN"; storyline_id: string; title?: string; hypothesis?: string; phase?: string; windows?: unknown[]; links?: unknown[]; briefing?: Record<string, unknown>; [key: string]: unknown }
  | { type: "SYNC_FOCUS"; storyline_id: string; source_window: string; focus_key: string; active?: boolean; lock?: boolean }
  | { type: "SCENE_RESOLVE"; storyline_id: string; summary_badge?: string; collapse_mode?: string; resolved_by?: string };

export type ParsedScene = { ok: true; messages: SceneMessage[] } | { ok: false; error: string };

export interface SceneRow { key: string; name: string; text: string }
export interface DeckOrigin {
  eventId: string; sender: string; conversation?: string; via?: string; sourceEvent?: string;
  version: number | null; source: string; ambiguous: boolean;
}
export interface SceneChoice { author: string; line: string; origin: DeckOrigin }
export interface SceneWindow { origin?: DeckOrigin; answered?: boolean; id: string; title: string; component: string; kind: string; severity: string; rows: SceneRow[] }
export interface SceneLinkText { from: { window: string; key: string }; to: { window: string; key: string }; relation: string; text: string }
export interface SceneDescription {
  storyline: string; title: string; phase: string; hypothesis: string;
  windows: SceneWindow[]; links: SceneLinkText[]; beats: string[]; sources: string[];
}
export interface Storyline {
  id: string; title: string; windows: Map<string, SceneWindow>; resolved: string | null;
  author: string; eventId: string; at: number;
}
export type SceneEvent = { conversation?: string; via?: string | null; source_event?: string | null; id: string; sender: string; kind: string; text: string; ts: number };

export const SCENE_PROTOCOL: string;
export const SCENE_LANGUAGES: Set<string>;
export const SCENE_ACTION_PREFIX: string;
export const MAX_SCENE_BYTES: number;
export const MAX_MESSAGES: number;
export const MAX_STORYLINE_ID: number;
export const CARD_PREFIX: string;
export const FRESH_MS: number;
export function isSceneLanguage(language: unknown): boolean;
export function isSceneFocus(message: unknown): message is Extract<SceneMessage, { type: "SYNC_FOCUS" }>;
export function parseScene(source: string): ParsedScene;
export function parseSceneFence(source: string): ParsedScene;
export function wireStoryline(conversation: string, storylineId: string): string;
export function toWire<T extends SceneMessage>(message: T, conversation: string, options?: { captionsOnly?: boolean }): T;
export function fromWire(wireId: unknown, conversation: string): string | null;
export function describeScene(spawn: SceneMessage): SceneDescription;
export function sceneText(messages: readonly SceneMessage[]): string;
export function indexScenes(events: readonly SceneEvent[]): Map<string, Storyline>;
export function pendingScenes(events: readonly SceneEvent[], options: { now: number; sent: { has(key: string): boolean }; freshMs?: number }): { key: string; eventId: string; author: string; messages: SceneMessage[] }[];
export function sceneActionLine(action: { storyline_id: string; window: string; action_id: string; label?: string }): string;
export function deliverChoice(known: { chosen: string; unsent: string }, label: string, send: () => unknown): Promise<boolean>;
export function readSceneActionLine(text: string): { storyline_id: string; window: string; action_id: string; label: string } | null;
export const MAX_ACTION_PAYLOAD_CHARS: number;
/** A value in an answer's payload: text, a number, true or false. */
export type ActionScalar = string | number | boolean;
export interface UserAction {
  storyline_id: string; source_window: string; action_id: string;
  /** The window's version when the person answered; null when the window had none. */
  version: number | null;
  payload: Record<string, ActionScalar | string[] | Record<string, ActionScalar>> | null;
}
export function readUserAction(message: unknown): UserAction | null;
export function actionFromAurelia(message: Record<string, unknown>, conversation: string, stories: Map<string, Storyline>): SceneChoice | null;
export function sceneReply(client: import("./widget-reply.mjs").ReplyClient, conversation: string, choice: SceneChoice, ready: string[]): Promise<{ line: string; to: string[] }>;
