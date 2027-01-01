import { useState } from "react";
import { IN_APP } from "../../api";
import { dateAndTime, num } from "../../fmt";
import { sentence } from "../backend";
import { DataTable, Section, type Column } from "../kit";
import { npmInventory } from "./api";
import { compareAudit, readLocalJson, type Comparison, type ComparisonRow } from "./npm-audit.mjs";
import type { Pack } from "./packs.mjs";

const labels = {
  match: "Same version · review",
  different: "Different version · check dates",
  name: "Name only · version unknown",
  absent: "Name missing from pack",
};
const columns: Column<ComparisonRow>[] = [
  { id: "name", label: "npm package", render: row => <code>{row.name}</code> },
  { id: "version", label: "Audit path in lock file", render: row => row.version ?? "Unknown" },
  { id: "pack", label: "In pack", render: row => row.inPack || "—" },
  { id: "result", label: "Comparison", render: row => labels[row.status] },
];
const pageSize = 50;

function Results({ result }: { result: Comparison }) {
  const [start, setStart] = useState(0);
  const { listed, matches, rows, records, unresolved, other, omitted, skipped } = result;
  return <>
    <div role="status">
      <p>{listed ? <>The pack lists {num(listed)} distinct npm package versions. {num(matches)} have an exact match in the supplied files.</> : "No usable npm versions in this pack."}</p>
      {!records && <p>This report lists no flagged packages.</p>}
      {!result.withLock && <p>Without a lock file, only package names can be compared.</p>}
      {unresolved > 0 && <p>Missing or unresolved installation paths in the lock file or report — {num(unresolved)}. Check that the files belong together.</p>}
      {skipped > 0 && <p>Unusable report records skipped — {num(skipped)}.</p>}
      <p className="kit-note">Outside this comparison — {num(other)} non-npm entries and {num(omitted)} unusable pack entries. The report cannot establish which unlisted versions were checked.</p>
    </div>
    {rows.length > 0 && <DataTable caption="Flagged packages compared with the selected pack" columns={columns}
      rows={rows.slice(start, start + pageSize)} rowKey={row => row.name + ":" + row.version} height="32vh" />}
    {rows.length > pageSize && <div className="kit-row">
      <button className="btn ghost" type="button" disabled={!start} onClick={() => setStart(start - pageSize)}>Previous</button>
      <span aria-live="polite">{num(start + 1)}–{num(Math.min(start + pageSize, rows.length))} of {num(rows.length)}</span>
      <button className="btn ghost" type="button" disabled={start + pageSize >= rows.length} onClick={() => setStart(start + pageSize)}>Next</button>
    </div>}
  </>;
}

function ComparisonFiles({ id }: { id: string }) {
  const [audit, setAudit] = useState<File | null>(null);
  const [lock, setLock] = useState<File | null>(null);
  const [result, setResult] = useState<Comparison | null>(null);
  const [busy, setBusy] = useState(false), [problem, setProblem] = useState("");
  function clear() { setResult(null); setProblem(""); }
  async function compare() {
    if (!audit || busy) return;
    clear(); setBusy(true);
    try {
      const inventory = await npmInventory({ id });
      const report = await readLocalJson(audit, "audit");
      setResult(compareAudit(inventory, report, lock && await readLocalJson(lock, "lock")));
    } catch (error) { setProblem(sentence(error)); }
    finally { setBusy(false); }
  }
  return <>
    <p><label>npm audit JSON (format 2, up to 8 MiB) <input type="file" accept=".json,application/json" disabled={busy}
      onChange={e => { clear(); setAudit(e.target.files?.[0] ?? null); }} /></label></p>
    <p><label>Optional matching lock file (format 2 or 3, up to 20 MiB) <input type="file" accept=".json,application/json" disabled={busy}
      onChange={e => { clear(); setLock(e.target.files?.[0] ?? null); }} /></label></p>
    <button type="button" className="btn ghost" disabled={busy || !audit} onClick={() => void compare()}>{busy ? "Comparing…" : "Compare locally"}</button>
    {!audit && <p className="kit-note">Choose a report to compare.</p>}
    {problem && <p role="alert" className="kit-error">{problem}</p>}
    {result && <Results result={result} />}
  </>;
}

export function NpmUpkeep({ packs }: { packs: Pack[] }) {
  const [id, setId] = useState("");
  const selected = packs.find(pack => pack.id === id);
  return <Section title="Compare an npm audit offline">
    <p className="kit-note">Use a saved report and the package-lock.json or npm-shrinkwrap.json from that audit. Only the pack is verified. The chosen files stay in this window. A match is a prompt for review. Different versions may mean stale or unrelated files.</p>
    {!IN_APP && <p>Browser demo using a sample pack with lantern-demo 1.0.0. Pack verification is simulated.</p>}
    {packs.length ? <label>Evidence pack <select value={selected?.id ?? ""} onChange={e => setId(e.target.value)}>
      <option value="">Choose a pack…</option>
      {packs.map(pack => <option key={pack.id} value={pack.id}>{pack.project} · {pack.commit.slice(0, 8)} · {dateAndTime(pack.created_ms)} · {pack.id}</option>)}
    </select></label> : <p>Make a local pack to compare its package list.</p>}
    {selected && <ComparisonFiles key={selected.id} id={selected.id} />}
  </Section>;
}
