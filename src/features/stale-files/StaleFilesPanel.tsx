import { useMemo, useState } from "react";
import { num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { CapabilitySwitch, DataTable, Dialog, Section, type Column } from "../kit";
import type { PanelProps } from "../registry";
import { askToClear, lookForStale, markOf, type Item } from "./api";

const size = (bytes: number) => (bytes >= 1e9 ? `${num(Math.round(bytes / 1e8) / 10)} GB` : bytes >= 1e6 ? `${num(Math.round(bytes / 1e6))} MB` : bytes ? "Under 1 MB" : "Hardly any");
const MOST = 8;

export function StaleFilesPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("stale_files"), { data, error, loading, refresh } = useEngine(() => lookForStale(), "stale-files/changed", [on]);
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set()), [said, setSaid] = useState<{ text: string; bad: boolean } | null>(null);
  const stale = useMemo(() => data?.stale ?? [], [data]), chosen = stale.map(markOf).filter((mark) => picked.has(mark));
  const [asking, setAsking] = useState(false);
  const selectedBytes = stale.reduce((sum, item) => sum + (picked.has(markOf(item)) ? item.bytes : 0), 0);
  const columns = useMemo<Column<Item>[]>(() => [
    { id: "name", label: "Left behind", sort: (item) => item.name, render: (item) => (
      <label className="stale-pick">
        <input type="checkbox" disabled={asking || loading} checked={picked.has(markOf(item))} onChange={() => { setSaid(null); setPicked((now) => { const next = new Set(now), mark = markOf(item); if (!next.delete(mark)) next.add(mark); return next; }); }} />
        <span><span className="stale-name">{item.name}</span>{item.kind === "copy" ? "A copy of a project" : `A branch in ${item.project}`}</span>
      </label>) },
    { id: "proof", label: "Why nothing is lost", render: (item) => item.proof },
    { id: "size", label: "On the disk", figure: true, sort: (item) => item.bytes, render: (item) => size(item.bytes) },
  ], [picked, asking, loading]);
  const ask = async () => {
    if (!ctx.conversation || !chosen.length || asking || loading || error) return;
    setAsking(true);
    try {
      await askToClear({ conversation: ctx.conversation, chosen });
      setSaid({ text: "The card is in the chat. Nothing is deleted before you approve it.", bad: false });
    } catch (reason) {
      setSaid({ text: sentence(reason), bad: true });
    } finally { setAsking(false); }
  };
  return (
    <Dialog size="wide" title="Clear up after finished work" note="Only what Consilium's own jobs made is looked at. Your folders, your other branches and your environments are not." onClose={onClose} footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="stale_files" />
      {on && <>
        <Section title="Can go" actions={<><button type="button" className="btn" disabled={loading || asking} onClick={() => { setSaid(null); setPicked(new Set()); void refresh(); }}>Look again</button><button type="button" className="btn primary" disabled={loading || asking || !!error || !chosen.length || chosen.length > MOST || !ctx.conversation} onClick={() => void ask()}>Delete the chosen…</button></>}
          note={chosen.length > MOST ? `Choose at most ${MOST} at a time, so that the card can name each of them.` : !ctx.conversation ? "Open a conversation first: the card that asks you goes there." : undefined}>
          {error ? <p className="kit-error" role="alert">{error}</p> : <DataTable caption="Left behind and proven to be safe elsewhere" columns={columns} rows={stale} rowKey={markOf} firstSort={{ column: "size", direction: "descending" }} empty={loading ? "Looking…" : "Nothing is left over."} />}
          {chosen.length > 0 && <p className="kit-note" role="status">{num(chosen.length)} selected · Estimated copy size · {size(selectedBytes)}</p>}
          {said && <p className={said.bad ? "kit-error" : "kit-note"} role={said.bad ? "alert" : "status"}>{said.text}</p>}
        </Section>
        {Boolean(data?.kept.length) && <Section title="Stays" note="Either a job still needs it, or it cannot be proven that its work is safe elsewhere.">
          <ul className="stale-kept">{data!.kept.map((kept) => <li key={kept.name}><span className="stale-name">{kept.name}</span><span className="stale-why">{kept.why}</span></li>)}</ul>
        </Section>}
      </>}
    </Dialog>
  );
}
