import { useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Section, type Column } from "../kit";
import { Question } from "../change-review/Question";
import type { PanelProps } from "../registry";
import { NpmUpkeep } from "./NpmUpkeep";
import { checkPack, copyPack, makePack, packView, pickFolder, removePack } from "./api";
import { checkedText, findingsText, grouped, type Checked, type Pack } from "./packs.mjs";

export function EvidencePanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("evidence_pack");
  const [busy, setBusy] = useState(false), [problem, setProblem] = useState(""), [said, setSaid] = useState("");
  const [checked, setChecked] = useState<Checked | null>(null), [removing, setRemoving] = useState<Pack | null>(null);
  const { data, error, refresh } = useEngine(() => packView({ conversation: ctx.conversation }), "evidence_pack/*", [ctx.conversation]);
  async function act(work: () => Promise<unknown>) {
    setBusy(true); setProblem(""); setSaid(""); setChecked(null);
    try { await work(); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  }
  const copy = (pack: Pack) => act(async () => {
    const folder = await pickFolder("Choose where the copy goes");
    if (folder) setSaid(`The copy is in ${await copyPack({ id: pack.id, folder })}.`);
  });
  const checkFolder = () => act(async () => { const folder = await pickFolder("Choose the folder of an evidence pack"); if (folder) setChecked(await checkPack({ folder })); });
  const columns: Column<Pack>[] = [
    { id: "created", label: "Made", sort: (pack) => pack.created_ms, render: (pack) => dateAndTime(pack.created_ms) },
    { id: "project", label: "Project", sort: (pack) => pack.project, render: (pack) => <>{pack.project} <code>{pack.commit.slice(0, 8)}</code></> },
    { id: "findings", label: "Findings", render: (pack) => findingsText(pack.findings) },
    { id: "files", label: "Files", figure: true, render: (pack) => num(pack.files) },
    { id: "do", label: "", render: (pack) => <span className="kit-row">
      <button type="button" className="btn ghost" disabled={busy} onClick={() => void act(async () => setChecked(await checkPack({ id: pack.id })))}>Check</button>
      <button type="button" className="btn ghost" disabled={busy} onClick={() => void copy(pack)}>Copy to…</button>
      <button type="button" className="btn ghost" disabled={busy} onClick={() => setRemoving(pack)}>Remove</button></span> },
  ];
  const result = checked && checkedText(checked), why = !on ? "Turn it on above first." : data?.why_not ?? null;
  return (
    <Dialog title="Evidence packs" note="What was checked in a project and what was found, in a signed folder that needs no network to be read." size="wide" onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={busy} onClick={() => void checkFolder()}>Check a folder…</button>
        <button type="button" className="btn primary" disabled={busy || !!why || !data} title={why ?? undefined} onClick={() => void act(async () => { await makePack({ conversation: ctx.conversation! }); await refresh(); setSaid("The pack is made."); })}>{busy ? "Working…" : "Make a pack"}</button></>}>
      <CapabilitySwitch id="evidence_pack" />
      {why && <p className="kit-note">{why}</p>}
      {(problem || error) && <p className="kit-error" role="alert">{problem || `The packs could not be read: ${error}`}</p>}
      {said && <p role="status">{said}</p>}
      {checked && result && <div className="guard-item kit" role="status">
        <span className="kit-row"><Badge tone={result.tone} mark>{result.text}</Badge><strong>{checked.project}, {dateAndTime(checked.created_ms)}</strong></span>
        <p className="guard-dim">{result.note}</p>
        {checked.faults.length > 0 && <ul>{checked.faults.map((fault) => <li key={fault}>{fault}</li>)}</ul>}
        {checked.signer && <code>Signed by {grouped(checked.signer)}</code>}
      </div>}
      {removing && <Question title="Remove this pack from this computer?" exact={removing.id} risk="high" why="Copies elsewhere stay. The next pack still names the one before it." approve="Remove" deny="Keep it"
        onOnce={async () => { await removePack({ id: removing.id }).catch((reason) => { throw new Error(sentence(reason)); }); setRemoving(null); await refresh(); }} onDeny={() => setRemoving(null)} />}
      <Section title="Packs on this computer">
        <DataTable caption="Evidence packs" columns={columns} rows={data?.packs ?? []} rowKey={(pack) => pack.id} height="40vh"
          empty={data ? <EmptyState title="No pack yet.">A pack holds the review of the whole project, the reviews of its changes, the rules and what they stand for, the last drills, the packages, and a report.</EmptyState> : "Reading…"} />
      </Section>
      {data && <NpmUpkeep packs={data.packs} />}
      {data?.fingerprint && <Section title="This computer's key" note="Give this to whoever checks a pack, in another way than the pack itself."><code className="guard-code">{grouped(data.fingerprint)}</code></Section>}
      <p className="kit-note">The rules look for known patterns, so no finding does not mean no fault. A pack is your computer's word, not a certificate for a standard.</p>
    </Dialog>
  );
}
