// What a feature says about its own tile: "Working, 3 of 8", "Needs a model". It is the way for
// something only the feature knows, usually from a signal it hears in `start`.
import type { TileState } from "./tiles.mjs";

let reports: Readonly<Record<string, TileState>> = {};
const listeners = new Set<() => void>();

/** Sets what the tile shows; null goes back to what the window knows. */
export function reportTile(id: string, state: TileState | null) {
  const before = reports[id];
  if (state ? before?.kind === state.kind && before.text === state.text : !before) return;
  const next = { ...reports };
  if (state) next[id] = state; else delete next[id];
  reports = next;
  listeners.forEach((tell) => tell());
}
export const readReports = () => reports;
export const subscribeReports = (tell: () => void) => { listeners.add(tell); return () => { listeners.delete(tell); }; };
