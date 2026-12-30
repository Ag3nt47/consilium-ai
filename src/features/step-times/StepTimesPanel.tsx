import { useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, CapabilitySwitch, DataTable, Dialog, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { clearSteps, stepsView, type StepRow } from "./api";

const ms = (value: number) => (value < 10 ? value.toFixed(1) : num(Math.round(value)));
const COLUMNS: Column<StepRow>[] = [
  { id: "name", label: "Request", sort: (row) => row.name, render: (row) => <code>{row.name}</code> },
  { id: "count", label: "Times", figure: true, sort: (row) => row.count, render: (row) => num(row.count) },
  { id: "mean", label: "Average ms", figure: true, sort: (row) => row.mean_ms, render: (row) => ms(row.mean_ms) },
  { id: "p95", label: "95 in 100 under", figure: true, sort: (row) => row.p95_ms, render: (row) => ms(row.p95_ms) },
  { id: "most", label: "Longest", figure: true, sort: (row) => row.most_ms, render: (row) => ms(row.most_ms) },
  { id: "waited", label: "Longest wait", figure: true, sort: (row) => row.waited_ms, render: (row) => ms(row.waited_ms) },
  { id: "total", label: "Altogether", figure: true, sort: (row) => row.total_ms, render: (row) => ms(row.total_ms) },
];

export function StepTimesPanel({ onClose }: PanelProps) {
  const { on } = useCapability("step_times"), [clearing, setClearing] = useState(false);
  const { data, error, refresh } = useEngine(() => stepsView(), "step-times/changed", [on]);
  return (
    <Dialog size="wide" title="The app's own steps" note="Milliseconds that the window's requests to the engine waited and ran. Names, counts and times only." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!data?.rows.length || clearing} onClick={() => setClearing(true)}>Begin anew</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="step_times" />
      {error ? <p className="kit-error" role="alert">{error}</p>
        : <DataTable caption="Requests to the engine" columns={COLUMNS} rows={data?.rows ?? []} rowKey={(row) => row.name} firstSort={{ column: "total", direction: "descending" }} empty={on ? "Nothing was counted yet. It is written down once a minute." : "Turn it on, and every request from then on is counted."} />}
      {data && data.rows.length > 0 && <p className="kit-note">Counted since {dateAndTime(data.since)} by {data.build}. A new build begins its own count.</p>}
      {clearing && <ApprovalRow title="Delete these numbers and begin anew?" why="Do this before a comparison. They cannot be brought back." approve="Begin anew" deny="Keep them"
        onOnce={async () => { await clearSteps().catch((reason) => { throw new Error(sentence(reason)); }); setClearing(false); await refresh(); }} onDeny={() => setClearing(false)} />}
    </Dialog>
  );
}
