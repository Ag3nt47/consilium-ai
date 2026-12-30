import { useEffect, useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, Tabs, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { MOST_FACTS, clearFacts, recentFacts } from "./api";
import { factRows, type FactRow } from "./facts.mjs";

const DAY = 86_400_000;
const SPANS = [{ id: "1", label: "Last day" }, { id: "7", label: "Last week" }, { id: "0", label: "Everything kept" }] as const;
const COLUMNS: Column<FactRow>[] = [
  { id: "name", label: "AI", sort: (row) => row.name, render: (row) => row.name },
  { id: "answers", label: "Answers", figure: true, sort: (row) => row.answers, render: (row) => num(row.answers) },
  { id: "tokens", label: "Tokens", figure: true, sort: (row) => row.tokens, render: (row) => (row.tokens === null ? "Not reported" : num(row.tokens)) },
  { id: "stoodIn", label: "Stood in", figure: true, sort: (row) => row.stoodIn, render: (row) => num(row.stoodIn) },
  { id: "failed", label: "Was replaced", figure: true, sort: (row) => row.failed, render: (row) => num(row.failed) },
  { id: "last", label: "Last answer", figure: true, sort: (row) => row.last, render: (row) => (row.last ? dateAndTime(row.last) : "None") },
];

export function TurnFactsPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("turn_facts");
  const [span, setSpan] = useState<(typeof SPANS)[number]["id"]>("1");
  const [clearing, setClearing] = useState(false);
  const { data, error, loading, refresh } = useEngine(() => recentFacts({ from: span === "0" ? 0 : Date.now() - Number(span) * DAY }), "features", [span]);
  // An answer is a new fact, and nothing signals one: read again when the council falls silent.
  useEffect(() => { if (!ctx.busy) void refresh(); }, [ctx.busy, refresh]);
  const rows = useMemo(() => factRows(data ?? [], (id) => ctx.agents.find((agent) => agent.id === id)?.name ?? id), [data, ctx.agents]);
  return (
    <Dialog title="Facts about each turn" note="Counts only. No question, answer or file name is ever kept here." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!data?.length || clearing} onClick={() => setClearing(true)}>Delete the log</button>
        <button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="turn_facts" />
      <Section title="By AI">
        <Tabs label="How far back" tabs={SPANS} value={span} onChange={setSpan}>
          {error ? <p className="kit-error" role="alert">The log could not be read: {error}</p>
            : <DataTable caption="Answers by each AI" columns={COLUMNS} rows={rows} rowKey={(row) => row.id} firstSort={{ column: "answers", direction: "descending" }}
              empty={loading && !data ? "Reading the log…" : <EmptyState title={on ? "Nothing in this time." : "The log is off."}>{on ? "The next answer in any conversation is counted here." : "Turn it on above, and each answer from then on is counted."}</EmptyState>} />}
          {(data?.length ?? 0) >= MOST_FACTS && <p className="kit-note">These are the newest {num(MOST_FACTS)} facts. Older ones in this time are kept but not counted here.</p>}
        </Tabs>
      </Section>
      {clearing && <ApprovalRow title="Delete every fact kept so far?" why="They cannot be brought back. The switch stays as it is." risk="high" approve="Delete" deny="Keep them"
        onOnce={async () => { await clearFacts().catch((reason) => { throw new Error(sentence(reason)); }); setClearing(false); await refresh(); }} onDeny={() => setClearing(false)} />}
    </Dialog>
  );
}
