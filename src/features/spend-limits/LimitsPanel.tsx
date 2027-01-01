import { useEffect, useMemo, useState } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, type Column } from "../kit";
import { amount } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { limitsView, saveLimits, type Limits, type Projection } from "./api";
import { costAt, nextEstimate, parseLimits, sharedTokenWarning, showCost, type Typed } from "./cost.mjs";

const questionChars = 400;
const limitTone = (used: number, max: number | null) => max && used >= max ? "bad" : max && used >= max * 0.8 ? "warn" : "info";
const typedFrom = (limits: Limits): Typed => ({
  all: limits.all?.toString() ?? "", money: limits.money?.toString() ?? "", each: Object.fromEntries(Object.entries(limits.each).map(([id, most]) => [id, String(most)])),
  read: Object.fromEntries(Object.entries(limits.prices).map(([id, price]) => [id, String(price.read)])), written: Object.fromEntries(Object.entries(limits.prices).map(([id, price]) => [id, String(price.written)])),
});

export function LimitsPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("spend_limits");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const members = ctx.members.map((agent) => agent.id).join(" ");
  const { data, error, refresh } = useEngine(() => limitsView({ conversation: ctx.conversation, targets: members.split(" ").filter(Boolean), rounds: 1, chars: questionChars }), "limits/changed", [ctx.conversation, members]);
  // Read again when an answer has ended. As a dependency it would take the fields away while someone types.
  useEffect(() => { if (!ctx.busy) void refresh(); }, [ctx.busy, refresh]);
  const [typed, setTyped] = useState<Typed | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const now = typed ?? (data ? typedFrom(data.limits) : null);
  const total = Object.values(data?.used ?? {}).reduce((sum, one) => sum + one.read + one.written, 0);
  // Usage may include cloud AIs that are no longer in the council.
  const unpriced = data ? Object.entries(data.used).reduce((sum, [id, use]) => data.limits.prices[id] ? sum : sum + use.read + use.written, 0) : 0;
  const change = (next: Partial<Typed>) => { if (now) { setTyped({ ...now, ...next }); setProblem(""); } };
  const save = async () => {
    if (!now || !data) return;
    setProblem("");
    setBusy(true);
    try {
      await saveLimits({ limits: parseLimits(now, nameOf) });
      setTyped(null);
      await refresh();
      ctx.toast("Limits saved.");
    } catch (reason) {
      setProblem(sentence(reason));
    } finally {
      setBusy(false);
    }
  };
  const cell = (id: string, field: "each" | "read" | "written", label: string) => (
    <input disabled={busy} className="measure-cell" inputMode="decimal" aria-label={`${nameOf(id)}: ${label}`} placeholder="None" value={now?.[field][id] ?? ""} onChange={(event) => change({ [field]: { ...now![field], [id]: event.target.value } })} />
  );
  const rows = (data?.next ?? []).filter((row) => !row.local);
  const columns: Column<Projection>[] = [
    { id: "agent", label: "AI", render: (row) => <>{nameOf(row.agent)} {row.over && <Badge tone="warn" mark title={row.over}>{on ? "Sits out" : "Over the limit"}</Badge>}</> },
    { id: "used", label: "Used in 24 hours", figure: true, render: (row) => {
      const used = data?.used[row.agent];
      if (!used) return "None reported";
      const cost = costAt(used, data?.limits.prices[row.agent]);
      return <>{amount(used.read + used.written)} tokens<br />{cost === null ? "No saved price" : `Cost ${showCost(cost)}`}</>;
    } },
    { id: "next", label: "Next answer, about", figure: true, render: (row) => {
      if (on && row.over) return "Excluded";
      if (row.read === null || row.written === null || !row.from_answers) return "No token history";
      return <>{amount(row.read + row.written)} tokens<br />{row.money === null ? "No saved price" : `Cost ${showCost(row.money)}`}
        <br />From {row.from_answers} {row.from_answers === 1 ? "answer" : "answers"}</>;
    } },
    { id: "each", label: "Most tokens", figure: true, render: (row) => cell(row.agent, "each", "most tokens in 24 hours") },
    { id: "read", label: "Price, 1M read", figure: true, render: (row) => cell(row.agent, "read", "price for a million tokens read") },
    { id: "written", label: "Price, 1M written", figure: true, render: (row) => cell(row.agent, "written", "price for a million tokens written") },
  ];
  const estimate = nextEstimate(rows, on);
  const warning = sharedTokenWarning(rows, on, total, data?.limits.all ?? null);
  return (
    <Dialog title="Spending limits" size="wide" note="For cloud AIs, over the last 24 hours. Models on this computer are never held back." onClose={onClose}
      footer={<>{typed && <button type="button" className="btn ghost" disabled={busy} onClick={() => { setTyped(null); setProblem(""); }}>Undo changes</button>}
        <button type="button" className="btn" disabled={!typed || busy} onClick={() => void save()}>Save limits</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <CapabilitySwitch id="spend_limits" />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {data && now && (
        <>
          <Section title="All cloud AIs together">
            <Meter label="Tokens in 24 hours" value={data.limits.all ? total : null} max={data.limits.all ?? 0} tone={limitTone(total, data.limits.all)}
              text={data.limits.all ? `${amount(total)} of ${amount(data.limits.all)}` : `${amount(total)}, no limit`} />
            {data.money !== null && <Meter label={unpriced ? "Cost for priced AIs only" : "Cost at saved prices"} value={data.limits.money ? data.money : null} max={data.limits.money ?? 0} tone={limitTone(data.money, data.limits.money)}
              text={data.limits.money ? `${showCost(data.money)} of ${showCost(data.limits.money)}` : `${showCost(data.money)}, no limit`} />}
            {unpriced > 0 && <p className="kit-note">{amount(unpriced)} tokens in the last 24 hours have no saved price. The money limit only applies to AIs with saved prices.</p>}
            {typed && <p className="kit-note">Figures use your saved prices and limits until you save changes.</p>}
            <div className="measure-fields">
              <label className="measure-field"><span>Most tokens in 24 hours</span><input disabled={busy} inputMode="numeric" placeholder="No limit" value={now.all} onChange={(event) => change({ all: event.target.value })} /></label>
              <label className="measure-field"><span>Most money in 24 hours</span><input disabled={busy} inputMode="decimal" placeholder="No limit" value={now.money} onChange={(event) => change({ money: event.target.value })} /></label>
            </div>
          </Section>
          <Section title="Each AI" note={`Estimates use a ${questionChars}-character question and one reply per AI, based on recent answers in this chat or other chats. Enter prices in your own currency.`}>
            <DataTable caption="Limits of each AI" columns={columns} rows={rows} rowKey={(row) => row.agent} empty={<EmptyState title="No cloud AI in the council." />} />
            {warning && <p role="status"><strong>{warning}</strong></p>}
            {estimate && <p>{estimate}</p>}
            <p className="kit-note">An answer under way is never cut off, so the last one can go past a limit. An AI whose provider reports no tokens cannot be limited.</p>
          </Section>
        </>
      )}
    </Dialog>
  );
}
