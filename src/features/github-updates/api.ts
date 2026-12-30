import { command } from "../backend";

export interface Item {
  id: string;
  name: string;
  kind: "tool" | "skill" | "module" | "project";
  installed: string;
  location: string;
  repo: string;
  path: string;
  latest: string;
  state: "unlinked" | "current" | "waiting" | "review" | "skipped" | "updated" | "error" | "pending";
  message: string;
  token: string;
  before: string;
  after: string;
  previous: number;
  wait_version: string;
  wait_until: number;
  replaced: boolean;
  reveal_only: boolean;
}

export interface View { enabled: boolean; checking: boolean; checked: number; items: Item[] }
export interface Decision { id: string; token: string; action: "approve" | "skip" | "restore"; previous: number }

const desktopOnly = (): never => { throw new Error("Open the desktop app to manage GitHub updates on this computer."); };

export const readUpdates = command<object, View>("github_updates_view", desktopOnly);
export const enableUpdates = command<{ enabled: boolean }, View>("github_updates_enable", desktopOnly);
export const checkUpdates = command<object, View>("github_updates_check", desktopOnly);
export const linkSource = command<{ id: string; repo: string; path: string }, View>("github_updates_link", desktopOnly);
export const decideUpdate = command<Decision, View>("github_updates_decide", desktopOnly);
