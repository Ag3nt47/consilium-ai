import { useState } from "react";
import { sentence } from "../backend";
import { DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { makeEdgeCases, type Made } from "./api";

const EXAMPLE = '[{"name": "Blue lamp", "amount": 12.5}, {"name": "Second shelf", "amount": 3}]';
const COLUMNS: Column<Made["cases"][number]>[] = [
  { id: "field", label: "Field", sort: (row) => row.field, render: (row) => row.field },
  { id: "what", label: "What is unusual", sort: (row) => row.what, render: (row) => row.what },
  { id: "value", label: "Value", render: (row) => { const text = JSON.stringify(row.record[row.field] ?? null); return text.length > 60 ? `${text.slice(0, 60)}…` : text; } },
];

export function EdgeCasesPanel({ ctx, onClose }: PanelProps) {
  const [sample, setSample] = useState("");
  const [seed, setSeed] = useState(1);
  const [made, setMade] = useState<Made | null>(null);
  const [problem, setProblem] = useState("");
  const make = async (next: number) => {
    setProblem(""); setSeed(next);
    try { setMade(await makeEdgeCases({ sample, seed: next })); } catch (reason) { setMade(null); setProblem(sentence(reason)); }
  };
  const copy = () => navigator.clipboard.writeText(made?.text ?? "").then(() => ctx.toast("Copied."), () => setProblem("The clipboard could not be used. Select the text below and copy it."));
  return (
    <Dialog title="Edge cases for a program" size="wide" note="Made on this computer. Your sample is read for its shape, and is neither kept nor sent." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={!made} onClick={() => void copy()}>Copy all</button>
        <button type="button" className="btn ghost" disabled={!made} onClick={() => { ctx.offerDraft(`Write tests for these inputs. They are made up.\n\n\`\`\`${made!.format}\n${made!.text}\`\`\``); onClose(); }}>Put in the message box</button>
        <button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <Section title="A few of your records" note="Paste JSON records or CSV with column names. Results copy the first 40 distinct field names (4,096 bytes total). Check those names before sharing.">
        <label className="measure-field"><span>Sample</span><textarea data-autofocus value={sample} placeholder={EXAMPLE} spellCheck={false} onChange={(event) => setSample(event.target.value)} /></label>
        <div className="kit-row">
          <button type="button" className="btn" onClick={() => void make(seed)}>Make edge cases</button>
          {made && <button type="button" className="btn ghost" onClick={() => void make(seed + 1)}>Other ordinary values</button>}
          {!sample && <button type="button" className="btn ghost" onClick={() => setSample(EXAMPLE)}>Use the example</button>}
        </div>
        {problem && <p className="kit-error" role="alert">{problem}</p>}
      </Section>
      {made ? (
        <Section title={`${made.cases.length} records`} note={`In each one, one field is unusual and the rest is ordinary.${made.left_out ? ` ${made.left_out} more were left out.` : ""} Fields: ${made.fields.map((field) => `${field.name} (${field.kind.replace("_", " ")}${field.optional ? ", may be empty" : ""})`).join(", ")}.`}>
          <DataTable caption="Edge cases" columns={COLUMNS} rows={made.cases} rowKey={(row) => `${row.field} ${row.what}`} height="280px" />
          <pre className="measure-text" data-code tabIndex={0}>{made.text}</pre>
        </Section>
      ) : <EmptyState title="Nothing made yet." />}
    </Dialog>
  );
}
