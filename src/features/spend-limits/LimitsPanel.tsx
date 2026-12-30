import { useEffect, useMemo, useState } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, type Column } from "../kit";
import { amount, typedMoney, typedNumber } from "../measuring/figures.mjs";
import { nameIn } from "../measuring/names";
import { KeepFocus } from "../measuring/KeepFocus";
import type { PanelProps } from "../registry";
import { limitsView, saveLimits, type Limits, type Projection } from "./api";

type Typed = { all: string; money: string; each: Record<string, string>; read: Record<string, string>; written: Record<string, string> };
const typedFrom = (limits: Limits): Typed => ({
  all: limits.all?.toString() ?? "", money: limits.money?.toString() ?? "", each: Object.fromEntries(Object.entries(limits.each).map(([id, most]) => [id, String(most)])),
  read: Object.fromEntries(Object.entries(limits.prices).map(([id, price]) => [id, String(price.read)])), written: Object.fromEntries(Object.entries(limits.prices).map(([id, price]) => [id, String(price.written)])),
});

export function LimitsPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("spend_limits");
  const nameOf = useMemo(() => nameIn(ctx), [ctx]);
  const members = ctx.members.map((agent) => agent.id).join(" ");
  const { data, error, refresh } = useEngine(() => limitsView({ conversation: ctx.conversation, targets: members.split(" ").filter(Boolean), rounds: 1, chars: 400 }), "limits/changed", [ctx.conversation, members]);
  // Read again when an answer has ended. As a dependency it would take the fields away while someone types.
  useEffect(() => { if (!ctx.busy) void refresh(); }, [ctx.busy, refresh]);
  const [typed, setTyped] = useState<Typed | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const now = typed ?? (data ? typedFrom(data.limits) : null);
  const total = Object.values(data?.used ?? {}).reduce((sum, one) => sum + one.read + one.written, 0);
  const change = (next: Partial<Typed>) => { if (now) { setTyped({ ...now, ...next }); setProblem(""); } };
  const save = async () => {
    if (!now || !data) return;
    setProblem("");
    const all = typedNumber(now.all), money = typedMoney(now.money);
    // An AI that is not in the council now keeps the limit it had.
    const each: Limits["each"] = {}, prices: Limits["prices"] = {};
    let wrong = Number.isNaN(all) || Number.isNaN(money);
    for (const id of new Set([...Object.keys(now.each), ...Object.keys(now.read), ...Object.keys(now.written)])) {
      const most = typedNumber(now.each[id]), read = typedMoney(now.read[id]), written = typedMoney(now.written[id]);
      if ([most, read, written].some((value) => Number.isNaN(value))) wrong = true;
      if ((read === null) !== (written === null)) { setProblem(`${nameOf(id)} needs both prices, or none.`); return; }
      if (most !== null) each[id] = most;
      if (read !== null && written !== null) prices[id] = { read, written };
    }
    if (wrong) { setProblem("Use whole numbers for tokens, and amounts such as 2.50 for money."); return; }
    setBusy(true);
    try { await saveLimits({ limits: { all, money, each, prices } }); setTyped(null); await refresh(); ctx.toast("Limits saved."); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  };
  const cell = (id: string, field: "each" | "read" | "written", label: string) => (
    <input className="measure-cell" inputMode="decimal" aria-label={`${nameOf(id)}: ${label}`} placeholder="None" value={now?.[field][id] ?? ""} onChange={(event) => change({ [field]: { ...now![field], [id]: event.target.value } })} />
  );
  const rows = (data?.next ?? []).filter((row) => !row.local);
  const columns: Column<Projection>[] = [
    { id: "agent", label: "AI", render: (row) => <>{nameOf(row.agent)} {row.over && <Badge tone="warn" mark title={row.over}>{on ? "Sits out" : "Over the limit"}</Badge>}</> },
    { id: "used", label: "Used in 24 hours", figure: true, render: (row) => { const used = data?.used[row.agent]; return used ? amount(used.read + used.written) : "0 reported"; } },
    { id: "next", label: "Next answer, about", figure: true, render: (row) => (row.read === null ? "Not known yet" : amount(row.read + (row.written ?? 0))) },
    { id: "each", label: "Most tokens", figure: true, render: (row) => cell(row.agent, "each", "most tokens in 24 hours") },
    { id: "read", label: "Price, 1M read", figure: true, render: (row) => cell(row.agent, "read", "price for a million tokens read") },
    { id: "written", label: "Price, 1M written", figure: true, render: (row) => cell(row.agent, "written", "price for a million tokens written") },
  ];
  const cost = rows.map((row) => row.money).filter((money): money is number => money !== null);
  return (
    <Dialog title="Spending limits" size="wide" note="For cloud AIs, over the last 24 hours. Models on this computer are never held back." onClose={onClose}
      footer={<>{typed && <button type="button" className="btn ghost" onClick={() => { setTyped(null); setProblem(""); }}>Undo changes</button>}
        <button type="button" className="btn" disabled={!typed || busy} onClick={() => void save()}>Save limits</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <KeepFocus />
      <CapabilitySwitch id="spend_limits" />
      {(error || problem) && <p className="kit-error" role="alert">{problem || error}</p>}
      {data && now && (
        <>
          <Section title="All cloud AIs together">
            <Meter label="Tokens in 24 hours" value={data.limits.all ? total : null} max={data.limits.all ?? 0} tone={data.limits.all && total >= data.limits.all ? "bad" : data.limits.all && total >= data.limits.all * 0.8 ? "warn" : "info"}
              text={data.limits.all ? `${amount(total)} of ${amount(data.limits.all)}` : `${amount(total)}, no limit`} />
            {data.money !== null && <Meter label="Cost at your prices" value={data.limits.money ? data.money : null} max={data.limits.money ?? 0} tone="info" text={data.limits.money ? `${data.money.toFixed(2)} of ${data.limits.money.toFixed(2)}` : `${data.money.toFixed(2)}, no limit`} />}
            <div className="measure-fields">
              <label className="measure-field"><span>Most tokens in 24 hours</span><input inputMode="numeric" placeholder="No limit" value={now.all} onChange={(event) => change({ all: event.target.value })} /></label>
              <label className="measure-field"><span>Most money in 24 hours</span><input inputMode="decimal" placeholder="No limit" value={now.money} onChange={(event) => change({ money: event.target.value })} /></label>
            </div>
          </Section>
          <Section title="Each AI" note="The next answer is estimated from this AI's latest ones here. Consilium knows no prices: enter what you pay, in your own currency.">
            <DataTable caption="Limits of each AI" columns={columns} rows={rows} rowKey={(row) => row.agent} empty={<EmptyState title="No cloud AI in the council." />} />
            {cost.length > 0 && <p>One message to all of them costs about {cost.reduce((sum, one) => sum + one, 0).toFixed(3)} at your prices.</p>}
            <p className="kit-note">An answer under way is never cut off, so the last one can go past a limit. An AI whose provider reports no tokens cannot be limited.</p>
          </Section>
        </>
      )}
    </Dialog>
  );
}
