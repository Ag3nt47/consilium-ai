import { onSignal } from "../backend";
import { reportTile } from "../tile-reports";
import type { TileState } from "../tiles.mjs";
import type { Report } from "./api";

const SAYS: Partial<Record<Report["outcome"], TileState>> = { sent_back: { kind: "working", text: "A failure went back" }, gave_up: { kind: "needs", text: "A check still fails" } };

/** The tile says that checks are running, and how the last ones came out. */
export function start() {
  return onSignal<{ running: boolean; outcome?: Report["outcome"] | null } | null>("preflight/changed", (now) => {
    // Changed rules say nothing about a check.
    if (now) reportTile("preflight", now.running ? { kind: "working", text: "Checking" } : now.outcome ? SAYS[now.outcome] ?? null : null);
  });
}
