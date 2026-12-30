import { useMemo, useRef } from "react";
import { DraftCard } from "../../WidgetCard";
import { useCapability } from "../capabilities";
import { grownCard } from "./growing.mjs";

/** A card as far as it is written, or `waiting` while there is nothing of it to see. Nothing in it can be pressed. */
export function GrowingCard({ source, by, waiting, always = false }: { source: string; by: string; waiting: string; always?: boolean }) {
  const { on } = useCapability("live_cards");
  const last = useRef<string | null>(null);
  const grown = useMemo(() => (on || always ? grownCard(source) : null), [source, on, always]);
  // Between two items there can be a moment when nothing passes. What was there stays.
  if (grown) last.current = grown;
  const shown = on || always ? grown ?? last.current : null;
  return shown ? <DraftCard source={shown} by={by} /> : <div className="live-draft-drawn">{waiting}…</div>;
}
