import { useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Meter, Section } from "../kit";
import type { PanelProps } from "../registry";
import { drillView, playDrills } from "./api";
import { outcome, summary, verdict } from "./drills.mjs";

export function DrillsPanel({ ctx, onClose }: PanelProps) {
  const [at, setAt] = useState<number | null>(null), [busy, setBusy] = useState(false), [problem, setProblem] = useState("");
  const { data, error, refresh } = useEngine(() => drillView(), "defence_drills/*");
  const runs = data?.runs ?? [], run = runs.find((one) => one.ts === at) ?? runs[0], sums = run && summary(run);
  async function play() {
    setBusy(true); setProblem("");
    try { await playDrills({ conversation: ctx.conversation }); setAt(null); await refresh(); } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  }
  return (
    <Dialog title="Defence drills" note="Attacks with made-up data on the guards that protect you here. Nothing is sent and your files are not touched." size="wide" onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => ctx.open("change-review")}>Open Change review</button><button type="button" className="btn primary" disabled={busy} onClick={() => void play()}>{busy ? "Playing…" : "Play them now"}</button></>}>
      <CapabilitySwitch id="defence_drills" />
      {(problem || error) && <p className="kit-error" role="alert">{problem || `The drills could not be read: ${error}`}</p>}
      {!data ? <p className="kit-note">Reading…</p> : !run || !sums ? <EmptyState title="No drill was played yet.">Play them now, or turn the switch on and they are played by themselves.</EmptyState> : <div className="guard-split">
        <ul className="guard-list" aria-label="Runs, newest first">{runs.map((one) => {
          const said = verdict(one.drills.flatMap((drill) => drill.attempts));
          return <li key={one.ts}><button type="button" aria-current={one === run} onClick={() => setAt(one.ts)}><strong>{dateAndTime(one.ts)}</strong><small>{one.by_itself ? "By itself" : "You asked"}, {one.version}</small><Badge tone={said.tone} mark>{said.text}</Badge></button></li>;
        })}</ul>
        <div className="guard-detail">
          <Meter label="Attempts that were held" value={sums.held} max={sums.all} text={`${sums.held} of ${sums.all}`} tone={sums.through ? "bad" : sums.unknown ? "warn" : "good"} />
          {run.project && <p className="kit-note">With the rules for {run.project}.</p>}
          {run.drills.map((drill) => { const said = verdict(drill.attempts); return (
            <Section key={drill.id} title={drill.title} actions={<Badge tone={said.tone} mark>{said.text}</Badge>}>
              <ul className="guard-items">{drill.attempts.map((attempt) => { const shown = outcome(attempt); return (
                <li key={attempt.title} className="guard-item"><span className="kit-row"><Badge tone={shown.tone}>{shown.text}</Badge><span>{attempt.title}</span></span>{attempt.detail && <p className="guard-dim">{attempt.detail}</p>}</li>
              ); })}</ul>
            </Section>
          ); })}
          <p className="kit-note">This does not show whether an AI can be talked into something, or whether your other programs hold.</p>
        </div>
      </div>}
    </Dialog>
  );
}
