import { useId, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Section } from "../kit";
import { Question } from "../change-review/Question";
import type { FeatureContext, PanelProps } from "../registry";
import { askRepair, forgetRepair, mergeRepair, repairPatch, repairView, stopRepair, type View } from "./api";
import { atWork, runs, stateOf, type Repair } from "./repairs.mjs";

function Ask({ view, ctx, on }: { view: View | null; ctx: FeatureContext; on: boolean }) {
  const [fault, setFault] = useState(""), [own, setOwn] = useState<string | null>(null), [tries, setTries] = useState(3);
  const [busy, setBusy] = useState(false), [problem, setProblem] = useState("");
  const list = useId(), command = own ?? view?.commands[0] ?? "";
  const why = !on ? "Turn it on above first." : view?.why_not ?? null;
  async function ask() {
    setBusy(true); setProblem("");
    try {
      await askRepair({ conversation: ctx.conversation!, fault, command, tries });
      setFault(""); ctx.toast("The request is in the chat. Nothing begins before you approve it.");
    } catch (reason) { setProblem(sentence(reason)); } finally { setBusy(false); }
  }
  return (
    <Section title="Ask for a repair" note="You then approve it in the chat, with the exact fault, project and command. The work is done in a copy that has only what is committed; your own files are not touched.">
      <div className="guard-form">
        <label>What is wrong<input value={fault} maxLength={400} onChange={(event) => setFault(event.target.value)} placeholder="The total is wrong when a basket is empty" /></label>
        <label>The command that runs your tests<input value={command} list={list} spellCheck={false} onChange={(event) => setOwn(event.target.value)} /></label>
        <datalist id={list}>{view?.commands.map((one) => <option key={one} value={one} />)}</datalist>
        <label>Tries at the test, and again at the repair<select value={tries} onChange={(event) => setTries(Number(event.target.value))}>{[1, 2, 3, 4, 5].map((count) => <option key={count}>{count}</option>)}</select></label>
        {problem && <p className="kit-error" role="alert">{problem}</p>}
        <div className="kit-row"><button type="button" className="btn primary" disabled={busy || !!why || !view || !fault.trim() || !command.trim()} onClick={() => void ask()}>Put the request in the chat</button>{why && <span className="kit-note">{why}</span>}</div>
      </div>
    </Section>
  );
}

function OneRepair({ repair, ctx, refresh }: { repair: Repair; ctx: FeatureContext; refresh: () => Promise<void> }) {
  const [patch, setPatch] = useState<string | null>(null), [asking, setAsking] = useState<"merge" | "forget" | null>(null), [problem, setProblem] = useState("");
  const ran = runs(repair);
  const look = async () => { setProblem(""); try { setPatch(patch === null ? await repairPatch({ id: repair.id }) : null); } catch (reason) { setProblem(sentence(reason)); } };
  const done = (work: (args: { id: string }) => Promise<void>) => async () => {
    await work({ id: repair.id }).catch((reason) => { throw new Error(sentence(reason)); });
    setAsking(null); await refresh();
  };
  return (
    <div className="guard-detail kit">
      <div><h4>{repair.fault}</h4><p className="guard-dim">{repair.project}, {dateAndTime(repair.started)}. <code>{repair.command}</code> ran {ran.count === 1 ? "once" : `${ran.count} times`}.</p></div>
      {repair.why && <p className={repair.state === "gave_up" ? "kit-error" : "kit-note"}>{repair.why}</p>}
      {repair.files.length > 0 && <p className="kit-note">Changed: {repair.files.join(", ")}. Branch: <code>{repair.branch}</code></p>}
      <ul className="guard-items">{repair.steps.map((step, at) => (
        <li key={at} className="guard-item">
          <span className="kit-row"><strong>{step.text}</strong>{step.passed !== null && step.passed !== undefined && <Badge tone={step.passed ? "good" : "warn"} mark>{step.passed ? "Passed" : "Failed"}</Badge>}</span>
          {step.output && <details><summary>What it printed</summary><pre className="guard-code" tabIndex={0}>{step.output}</pre></details>}
        </li>
      ))}</ul>
      {problem && <p className="kit-error" role="alert">{problem}</p>}
      {patch !== null && <pre className="guard-code" tabIndex={0} aria-label="The change">{patch || "There is no change."}</pre>}
      {!asking && <div className="kit-row">
        {atWork(repair) ? <button type="button" className="btn ghost" onClick={() => void stopRepair({ id: repair.id }).catch((reason) => ctx.fail(sentence(reason)))}>Stop</button> : <>
          {(repair.state === "ready" || repair.state === "merged") && <button type="button" className="btn ghost" onClick={() => void look()}>{patch === null ? "Show the change" : "Hide the change"}</button>}
          {repair.state === "ready" && <button type="button" className="btn primary" onClick={() => setAsking("merge")}>Merge it</button>}
          <button type="button" className="btn ghost" onClick={() => setAsking("forget")}>Remove</button></>}
      </div>}
      {asking === "merge" && <Question title="Merge this repair into your project?" exact={repair.branch} why="Look at the change first. It becomes a commit on the branch you are on." approve="Merge" deny="Not now" onOnce={done(mergeRepair)} onDeny={() => setAsking(null)} />}
      {asking === "forget" && <Question title="Remove this repair?" exact={repair.branch} risk="high" why={repair.state === "ready" ? "It was not merged. Its branch is deleted, and the change with it." : "It is taken off this list, and its branch is deleted unless it is merged."} approve="Remove" deny="Keep it" onOnce={done(forgetRepair)} onDeny={() => setAsking(null)} />}
    </div>
  );
}

export function RepairPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("repair_loop");
  const [chosen, setChosen] = useState<string | null>(null);
  const { data, error, refresh } = useEngine(() => repairView({ conversation: ctx.conversation }), "repair_loop/*", [ctx.conversation]);
  const repairs = data?.repairs ?? [], repair = repairs.find((one) => one.id === chosen) ?? repairs[0];
  return (
    <Dialog title="Test-first repair" note="First a test that fails because of the fault, then the change that makes it pass. The test may not be changed after that." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="repair_loop" />
      {error && <p className="kit-error" role="alert">The repairs could not be read: {error}</p>}
      <Ask view={data} ctx={ctx} on={on} />
      <Section title="Repairs">
        {!data ? <p className="kit-note">Reading…</p> : repair ? <div className="guard-split">
          <ul className="guard-list" aria-label="Repairs, newest first">{repairs.map((one) => {
            const state = stateOf(one);
            return <li key={one.id}><button type="button" aria-current={one.id === repair.id} onClick={() => setChosen(one.id)}><strong>{one.fault}</strong><small>{dateAndTime(one.started)}</small><Badge tone={state.tone} mark>{state.text}</Badge></button></li>;
          })}</ul>
          <OneRepair key={repair.id} repair={repair} ctx={ctx} refresh={refresh} />
        </div> : <EmptyState title="No repair yet.">When a check that Consilium ran in a chat fails, it offers one there too, once that work is committed.</EmptyState>}
      </Section>
    </Dialog>
  );
}
