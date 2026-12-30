import { useEffect, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Tabs, type Tone } from "../kit";
import type { PanelProps } from "../registry";
import { dismissFix, fixesView, pushFix, type Fix } from "./api";

const STATES: Record<Fix["state"], { tone: Tone; text: string }> = {
  open: { tone: "warn", text: "No fix yet" }, waiting: { tone: "off", text: "Not on main yet" }, needs_you: { tone: "bad", text: "Needs you" },
  on_main: { tone: "good", text: "On main" }, dismissed: { tone: "off", text: "Dismissed" },
};
const over = (fix: Fix) => fix.state === "on_main" || fix.state === "dismissed";
const folder = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

function One({ fix, by, running, onChanged }: { fix: Fix; by: string; running: string | null; onChanged: () => void }) {
  const [asking, setAsking] = useState(false), [error, setError] = useState("");
  const going = running === fix.id, state = going ? { tone: "busy" as Tone, text: "Being checked" } : STATES[fix.state];
  const commit = fix.landed ?? fix.commit, where = fix.project ?? fix.workspace;
  const dismiss = (dismissed: boolean) => dismissFix({ id: fix.id, dismissed }).then(() => { setError(""); onChanged(); }, (reason) => setError(sentence(reason)));
  return (
    <Section title={fix.title} actions={<Badge tone={state.tone}>{state.text}</Badge>}
      note={`${dateAndTime(fix.found)}, ${by}${where ? `, ${folder(where)}` : ""}${commit ? `, commit ${commit.slice(0, 9)}` : ""}.`}>
      {fix.detail && <p>{fix.detail}</p>}
      {fix.said && <p className="evolve-why">{fix.said}</p>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {asking
        ? <ApprovalRow title="Check this fix and push it to main?" exact={commit ?? undefined} why="Only this commit goes, on top of the newest main. The project's checks run first, with your rights. A failed check stops it; where no check can run, your yes is enough."
            approve="Check and push" deny="Not now" onOnce={() => pushFix({ id: fix.id }).then(() => { setAsking(false); onChanged(); })} onDeny={() => setAsking(false)} />
        : !going && fix.state !== "on_main" && <div className="kit-row">
            {fix.commit && !over(fix) && <button type="button" className="btn" disabled={running !== null} onClick={() => setAsking(true)}>Push to main</button>}
            <button type="button" className="btn ghost" onClick={() => void dismiss(!over(fix))}>{over(fix) ? "Put back" : "Dismiss"}</button>
          </div>}
    </Section>
  );
}

export function FixesFoundPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("fixes_found"), { data, error, refresh } = useEngine(() => fixesView(), "fixes-found/changed");
  const [tab, setTab] = useState<"open" | "done">("open");
  useEffect(() => { void refresh(); }, [on, refresh]);
  const all = data?.entries ?? [], open = all.filter((fix) => !over(fix)), shown = tab === "open" ? open : all.filter(over);
  return (
    <Dialog size="wide" title="Bugs/Fixes found" note="What the AIs found or fixed on the way to something else, until it is on main." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="fixes_found" />
      <CapabilitySwitch id="fixes_push" />
      {error && <p className="kit-error" role="alert">{error}</p>}
      <Tabs label="Bugs and fixes" tabs={[{ id: "open", label: "Not settled", badge: open.length || undefined }, { id: "done", label: "Settled" }]} value={tab} onChange={setTab}>
        {shown.length
          ? <div className="evolve-parts">{shown.map((fix) => <One key={fix.id} fix={fix} by={ctx.agents.find((agent) => agent.id === fix.agent)?.name ?? fix.agent} running={data?.running ?? null} onChanged={() => void refresh()} />)}</div>
          : data && <EmptyState title={tab === "open" ? "Nothing is waiting." : "Nothing was settled yet."}>{on ? "An AI that finds or fixes something on the way reports it here by itself." : "Turn the list on above, and the AIs are told to report what they find."}</EmptyState>}
      </Tabs>
    </Dialog>
  );
}
