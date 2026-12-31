import { useEffect, useState } from "react";
import { EXTRA_KINDS } from "../../cards/index.mjs";
import { DraftCard } from "../../WidgetCard";
import { CapabilitySwitch, Dialog } from "../kit";
import type { PanelProps } from "../registry";
import { GrowingCard } from "./GrowingCard";

const OWN = ["decision", "heatmap", "network"];
const TITLES: Record<string, string> = { decision: "Where the notes are kept", heatmap: "When the checks run", network: "What calls what" };
const examples = EXTRA_KINDS.filter((kind) => OWN.includes(kind.type)).map((kind) => ({
  type: kind.type,
  source: JSON.stringify({ widget_id: `example-${kind.type}`, type: kind.type, version: 1, title: TITLES[kind.type], lifecycle_state: "ready", source_run_id: "example", data: kind.example }, null, 1),
}));

/** One example typed out as an AI would send it, a few letters at a time. */
function Written({ source }: { source: string }) {
  const [length, setLength] = useState(0);
  useEffect(() => {
    if (length >= source.length) return;
    const timer = window.setTimeout(() => setLength(length + 9), 40);
    return () => window.clearTimeout(timer);
  }, [length, source]);
  return <GrowingCard source={source.slice(0, length)} by="Example" waiting="Drawing a card" always />;
}

export function MoreCardsPanel({ onClose }: PanelProps) {
  const [run, setRun] = useState(0);
  return (
    <Dialog title="More cards" note="Examples drawn by the same code as a card in the chat. The numbers in them are made up." size="wide" className="more-cards" onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => setRun(run + 1)}>Watch them being written</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <div className="more-cards-switches"><CapabilitySwitch id="more_cards" /><CapabilitySwitch id="live_cards" /></div>
      <div className="more-cards-examples">
        {examples.map(({ type, source }) => <div key={type}>{run ? <Written key={run} source={source} /> : <DraftCard source={source} by="Example" />}</div>)}
      </div>
    </Dialog>
  );
}
