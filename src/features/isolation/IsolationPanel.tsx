import { useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { checkIsolation, copyPatch, isolationView, saveIsolation, settleCopy } from "./api";
import { RUNGS, rungState, usedText, type IsolationSettings, type KeptCopy, type Rung, type RungRow } from "./words.mjs";

export function IsolationPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("isolation_ladder");
  const { data, error, refresh } = useEngine(() => isolationView({ conversation: ctx.conversation }), "isolation/changed", [ctx.conversation]);
  const [testing, setTesting] = useState(false);
  const [failed, setFailed] = useState("");
  const [open, setOpen] = useState<{ id: string; text: string } | null>(null);
  const attempt = async (work: () => Promise<unknown>) => { setFailed(""); try { await work(); } catch (reason) { setFailed(sentence(reason)); } await refresh(); };
  const save = (change: Partial<IsolationSettings>) => data && void attempt(() => saveIsolation({ settings: { ...data.settings, ...change } }));
  const test = async () => { setTesting(true); await attempt(() => checkIsolation({})); setTesting(false); };
  const columns: Column<RungRow>[] = data ? [
    { id: "rung", label: "Kind, strongest first", render: (row) => RUNGS.find((rung) => rung.id === row.rung)?.name },
    { id: "state", label: "Here", render: (row) => { const state = rungState(row, data, on); return <Badge tone={state.tone} mark>{state.text}</Badge>; } },
    { id: "keeps", label: "What it does", render: (row) => <>{RUNGS.find((rung) => rung.id === row.rung)?.keeps}{row.rung !== "copy" || row.state === "missing" ? <><br /><span className="kit-note">{row.detail}</span></> : null}</> },
  ] : [];
  return (
    <Dialog title="Isolation" size="wide" note="Each kind counts only after it has held in a test on this computer." onClose={onClose}
      footer={<><button type="button" className="btn ghost" disabled={testing} onClick={() => void test()}>{testing ? "Testing…" : "Test now"}</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="isolation_ladder" />
      <CapabilitySwitch id="isolate_ai_turns" />
      {(error || failed) && <p className="kit-error" role="alert">{error || failed}</p>}
      {data && <>
        <Section title="On this computer">
          <p role="status">{usedText(data, on)}</p>
          <DataTable caption="Kinds of isolation" columns={columns} rows={data.rungs} rowKey={(row) => row.rung} />
        </Section>
        {data.copies.length > 0 && <Section title="Changes waiting in copies" note="Commands made these in a throwaway copy. The project does not have them yet.">
          {data.copies.map((copy) => <Kept key={copy.id} copy={copy} name={ctx.agents.find((agent) => agent.id === copy.agent)?.name ?? copy.agent} patch={open?.id === copy.id ? open.text : null}
            show={() => (open?.id === copy.id ? setOpen(null) : void copyPatch({ id: copy.id }).then((text) => setOpen({ id: copy.id, text }), (reason) => setFailed(sentence(reason))))}
            settle={async (bring) => { await settleCopy({ id: copy.id, bring }).catch((reason) => { throw new Error(sentence(reason)); }); await refresh(); }} />)}
        </Section>}
        <Section title="Limits">
          <div className="isolation-settings">
            <label className="isolation-field">The weakest kind you accept
              <select value={data.settings.floor} onChange={(event) => save({ floor: event.target.value as Rung })}>{RUNGS.map((rung) => <option key={rung.id} value={rung.id}>{rung.name}</option>)}</select>
              <span className="kit-note">When nothing as strong works, the command box waits and the chat says why.</span>
            </label>
            <label className="isolation-field">Container image
              <select value={data.settings.image} onChange={(event) => save({ image: event.target.value })}>
                <option value="">None: do not use containers</option>
                {[...new Set([...data.images, ...(data.settings.image ? [data.settings.image] : [])])].map((image) => <option key={image} value={image}>{image}</option>)}
              </select>
              <span className="kit-note">Only images that are already on this computer. Consilium downloads none. The image decides which tools a command finds.</span>
            </label>
            <label className="toggle"><input type="checkbox" checked={data.settings.network} onChange={(event) => save({ network: event.target.checked })} /> Let command boxes use the network</label>
            <label className="toggle"><input type="checkbox" checked={data.settings.emulate} onChange={(event) => save({ emulate: event.target.checked })} /> Allow an emulated virtual machine (every command then waits half a minute or more)</label>
          </div>
        </Section>
      </>}
    </Dialog>
  );
}

function Kept({ copy, name, patch, show, settle }: { copy: KeptCopy; name: string; patch: string | null; show: () => void; settle: (bring: boolean) => Promise<void> }) {
  return <>
    <ApprovalRow title={`${copy.files.length} changed ${copy.files.length === 1 ? "file" : "files"} from ${name}`} exact={copy.files.join("\n")} why={`${dateAndTime(copy.ts)}, for ${copy.project}`}
      approve="Bring into the project" deny="Throw away" onOnce={() => settle(true)} onDeny={() => settle(false)} />
    <div className="kit-row"><button type="button" className="btn ghost small-btn" aria-expanded={patch !== null} onClick={show}>{patch === null ? "Read the changes" : "Hide the changes"}</button></div>
    {patch !== null && <pre className="isolation-patch" tabIndex={0}>{patch}</pre>}
  </>;
}
