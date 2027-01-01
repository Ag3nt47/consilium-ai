import type { Mission } from "./mission.mjs";
import type { SceneMessage } from "./scene.mjs";

export interface CatchUpChat {
  conversation: string;
  title: string;
  latest: number;
  replies: number;
  by: string[];
  missions: Mission[];
  commands: number;
  failed: string[];
  failed_total: number;
  cut_off: string[];
  errors: number;
  newest: { event: string; sender: string; text: string } | null;
}
export interface CatchUp {
  since: number;
  until: number;
  chats: CatchUpChat[];
  more: number;
  tasks: string[];
  tasks_total: number;
  unread: number;
}
export type NameOf = (id: string) => string;
export const AWAY_MS: number;
export function awaySince(lastSeen: unknown, now: number): number | null;
export interface Presence { here(now: number): number | null; told(): void }
export function createPresence(store: { read(): string | null; write(now: number): void }): Presence;
export function hasNews(found: CatchUp | null): boolean;
export function awayText(ms: number): string;
export function chatLines(chat: CatchUpChat, nameOf: NameOf): { tone: "good" | "warn" | "bad" | "muted"; text: string }[];
export function headline(found: CatchUp, waiting: number): string;
export function catchUpScene(found: CatchUp, waiting: number, nameOf: NameOf, period?: "absence" | "day"): SceneMessage;
