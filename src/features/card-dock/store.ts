import { useSyncExternalStore } from "react";
import { MOST, readDock, toggled, type Docked } from "./dock.mjs";

const KEY = "consilium.card-dock";
const saved = () => { try { return localStorage.getItem(KEY); } catch { return null; } };
let dock: readonly Docked[] = readDock(saved());
const listeners = new Set<() => void>();

export function setDock(next: readonly Docked[]) {
  dock = next;
  // Without storage the dock still works until the window is closed.
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch { /* nothing to keep it in */ }
  for (const tell of listeners) tell();
}
const subscribe = (tell: () => void) => { listeners.add(tell); return () => { listeners.delete(tell); }; };
export const useDock = () => useSyncExternalStore(subscribe, () => dock);

/** Puts a card in the dock or takes it out. Answers why it could not, or nothing. */
export function toggleDocked(card: { conversation: string; id: string }): string {
  const next = toggled(dock, card);
  if (!next) return `The dock holds ${MOST} cards. Take one out first.`;
  setDock(next);
  return "";
}
