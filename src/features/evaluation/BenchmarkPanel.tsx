import { useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import { amount, saved } from "../measuring/figures.mjs";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { benchmark, runBenchmark, type Benchmark, type Measured } from "./api";

const COLUMNS: Column<Measured>[] = [
  { id: "name", label: "Conversation", render: (row) => row.name },
  { id: "messages", label: "Messages", figure: true, sort: (row) => row.messages, render: (row) => amount(row.messages) },
  { id: "system", label: "Instructions", figure: true, sort: (row) => row.system_chars, render: (row) => amount(row.system_chars) },
  { id: "history", label: "History", figure: true, sort: (row) => row.transcript_chars, render: (row) => amount(row.transcript_chars) },
  { id: "saved", label: "Against everything", figure: true, render: (row) => saved(row.full_chars, row.system_chars + row.transcript_chars) },
  { id: "time", label: "Put together in", figure: true, sort: (row) => row.build_us, render: (row) => `${(row.build_us / 1000).toFixed(1)} ms` },
];
const PAST: Column<Benchmark["history"][number]>[] = [
  { id: "ts", label: "When", sort: (row) => row[0], render: (row) => dateAndTime(row[0]) },
  { id: "version", label: "Build", render: (row) => row[1] },
  { id: "chars", label: "Characters in all", figure: true, sort: (row) => row[2], render: (row) => amount(row[2]) },
  { id: "latency", label: "Median (µs)", figure: true, sort: (row) => row[3]?.week?.median_us, render: (row) => amount(row[3]?.week?.median_us) },
  { id: "rate", label: "Prompts/s", figure: true, sort: (row) => row[3]?.week?.builds_per_second, render: (row) => amount(row[3]?.week?.builds_per_second) },
  { id: "memory", label: "Buffer bytes", figure: true, sort: (row) => row[3]?.week?.buffer_bytes, render: (row) => amount(row[3]?.week?.buffer_bytes) },
  { id: "guards", label: "Guards passed", figure: true, render: (row) => row[3] ? `${row[3].guards_held} of ${row[3].guards_total}` : "Not reported" },
];

export function BenchmarkPanel({ onClose }: PanelProps) {
  const { on } = useCapability("efficiency_benchmark");
  const { data, error, refresh } = useEngine(() => benchmark({}), "benchmark/changed");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const run = async () => {
    setBusy(true); setProblem("");
    try { await runBenchmark({}); await refresh(); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Efficiency benchmark" size="wide" note="What Consilium itself would send for the same made-up conversations. No AI is asked." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!on || busy} onClick={() => void run()}>{busy ? "Measuring…" : "Measure now"}</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <CapabilitySwitch id="efficiency_benchmark" />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {data?.worse.map((what) => <p key={what} className="kit-error" role="alert">{what}</p>)}
      {data?.newest ? (
        <>
          <Section title="What is sent" note={`Characters, measured ${dateAndTime(data.newest.ts)}. About four make a token. “Against everything” compares with the whole conversation and every guide.`}>
            <DataTable caption="Length of a request" columns={COLUMNS} rows={data.newest.measured} rowKey={(row) => row.name} />
          </Section>
          <Section title="Guards" note="Made-up secrets that must be masked, and commands that must always wait for you.">
            <div className="kit-row">{data.newest.guards.map((guard) => <Badge key={guard.name} mark tone={guard.held ? "good" : "bad"}>{guard.held ? "" : "Failed: "}{guard.name}</Badge>)}</div>
          </Section>
          <Section title="Build history" note="Timing and memory cover five builds of the same 600-message prompt. Buffer bytes show the largest combined capacity of the instructions and history. Other work can affect speed.">
            <DataTable caption="Build history" columns={PAST} rows={data.history} rowKey={(row) => String(row[0])} firstSort={{ column: "ts", direction: "descending" }} height="200px" />
          </Section>
        </>
      ) : !error && <EmptyState title={on ? "Not measured yet." : "The benchmark is off."}>{on ? "It runs once a day by itself, or now with the button below." : "Turn it on above. It then runs once a day and after every update."}</EmptyState>}
    </Dialog>
  );
}
