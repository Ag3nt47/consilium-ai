import { useEffect, useState, type FormEvent } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Changes } from "../evolve/Changes";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Tabs, type Tone } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { askProposal, askProposalMerge, proposalPatch, proposalsView, removeProposal, stopProposal, type Proposal, type ProposalsView, type Step, type Subject } from "./api";

const STATES: Record<Proposal["state"], { tone: Tone; text: string }> = {
  working: { tone: "busy", text: "At work" }, ready: { tone: "good", text: "Passed, waiting for you" }, failed: { tone: "bad", text: "Did not pass" },
  stopped: { tone: "warn", text: "Stopped" }, merged: { tone: "good", text: "Merged" },
};
const STEPS: Record<Step["state"], { tone: Tone; text: string }> = { done: { tone: "good", text: "Done" }, waiting: { tone: "off", text: "Not yet" }, failed: { tone: "bad", text: "Failed" } };
const FROM: Record<Subject["source"], string> = { checks: "failing on GitHub", list: "open in the project's list", you: "in your words", watch: "one approved GitHub commit" };

function One({ one, nameOf, ctx, onClose, onChanged }: { one: Proposal; nameOf: (id: string) => string; ctx: FeatureContext; onClose: () => void; onChanged: () => void }) {
  const [error, setError] = useState(""), [removing, setRemoving] = useState(false);
  const state = STATES[one.state];
  const act = (work: Promise<unknown>, then?: () => void) => work.then(() => { setError(""); then?.(); onChanged(); }, (reason) => setError(sentence(reason)));
  return (
    <Section title={one.subject.title} actions={<Badge tone={state.tone}>{state.text}</Badge>} note={`${dateAndTime(one.started)}, ${FROM[one.subject.source]}. Writer · ${one.writers.map(nameOf).join(", ")}${one.tokens ? `, ${num(one.tokens)} tokens` : ""}.`}>
      {one.state === "working" && <div className="kit-row"><p role="status">{one.doing}</p><button type="button" className="btn" onClick={() => void act(stopProposal({ id: one.id }))}>Stop</button></div>}
      {one.says && <p>{one.says}</p>}
      {one.why && <p className="evolve-why">{one.why}</p>}
      <ul className="evolve-steps" aria-label="The evidence">
        {one.before && <li><span className="kit-note">Checks before</span><span className="evolve-why">{one.before}</span></li>}
        {one.tried.map((tried, at) => <li key={at}><span className="kit-note">Try {at + 1}</span><span className="evolve-why">{tried.why ?? "Passed."}</span></li>)}
        {one.after && <li><span className="kit-note">Checks after</span><span className="evolve-why">{one.after}</span></li>}
        {one.commit && <li><span className="kit-note">Review</span><span className="evolve-why">{one.review && one.reviewer ? `${nameOf(one.reviewer)}: ${one.review}` : "No second AI gave a verdict. Read the changes with care."}</span></li>}
      </ul>
      {one.commit && <Changes key={`${one.id}:${one.commit}:${one.state}`} title={one.subject.title} commit={one.commit}
          read={() => proposalPatch({ id: one.id })} askMerge={one.state === "ready" ? () => askProposalMerge({ id: one.id }) : undefined}
          onRequested={() => { ctx.toast("The card is in the chat."); onClose(); }} />}
      {one.state === "ready" && <div className="kit-row"><button type="button" className="btn primary" onClick={() => void act(askProposalMerge({ id: one.id }), () => { ctx.toast("The card is in the chat."); onClose(); })}>Ask to merge it</button>
        <span className="kit-note">A card with the exact commits comes to the chat.</span></div>}
      {one.outcome.length > 0 && <ul className="evolve-steps" aria-label="How far it is">{one.outcome.map((step) => <li key={step.name}><Badge tone={STEPS[step.state].tone} title={STEPS[step.state].text}>{step.name}</Badge><span>{step.detail}</span></li>)}</ul>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {one.state !== "working" && (removing
        ? <ApprovalRow title="Take this proposal off the list?" why={one.state === "ready" ? "Its branch is deleted with it, and the change is gone." : "Its evidence is gone. What was merged stays."} risk="high" approve="Remove" deny="Keep it" onOnce={() => removeProposal({ id: one.id }).then(onChanged, (reason) => { throw new Error(sentence(reason)); })} onDeny={() => setRemoving(false)} />
        : <div className="kit-row"><button type="button" className="btn ghost" onClick={() => setRemoving(true)}>Remove</button></div>)}
    </Section>
  );
}

const watch: Subject = { title: "Repair one failing check on the approved commit", source: "watch", detail: "" };

function Ask({ view, conversation, nameOf, ctx, onClose }: { view: ProposalsView; conversation: string; nameOf: (id: string) => string; ctx: FeatureContext; onClose: () => void }) {
  const [picked, setPicked] = useState<Subject | null>(view.subjects[0] ?? null), [own, setOwn] = useState(""), [writer, setWriter] = useState(view.ready[0] ?? ""), [error, setError] = useState(""), [asking, setAsking] = useState(false);
  // A watcher refresh can insert or remove the first row while somebody is reading.
  // Never silently transfer that selection to a different proposal.
  const selected = picked === watch ? watch : view.subjects.find((item) => item.source === picked?.source && item.title === picked.title && item.detail === picked.detail);
  const stale = picked !== null && !selected;
  // A select with no matching option can display the first remaining AI.
  const writerReady = !!writer && view.ready.includes(writer);
  const reviewer = writerReady ? view.ready.find((id) => id !== writer) : undefined;
  const blocked = asking || stale || !writerReady || (picked === watch && (!reviewer || !view.checks.length));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (blocked) return;
    const subject: Subject = selected ?? { title: own.trim(), detail: "", source: "you" };
    if (!subject.title) { setError("Say what should be proposed."); return; }
    setAsking(true);
    askProposal({ conversation, subject, writer }).then(() => { ctx.toast("The card is in the chat. Nothing happens before you approve it."); onClose(); }, (reason) => { setError(sentence(reason)); setAsking(false); });
  };
  return (
    <form className="evolve-form" onSubmit={submit}>
      <fieldset className="evolve-whole"><legend>What the update is for</legend>
        <div className="evolve-choice" data-stack>
          {view.subjects.map((subject, at) => <label key={at}><input type="radio" name="subject" checked={subject === selected} onChange={() => setPicked(subject)} /><span>{subject.title} <small className="kit-note">{FROM[subject.source]}</small></span></label>)}
          <label><input type="radio" name="subject" checked={picked === watch} onChange={() => setPicked(watch)} />Watch this commit for a failing GitHub check</label>
          <label><input type="radio" name="subject" checked={!picked} onChange={() => setPicked(null)} />Something else</label>
        </div></fieldset>
      {picked === watch && <p className="kit-note evolve-whole" role="status">Approve one hour of monitoring for the current commit. A confirmed failure must also reproduce locally before an AI drafts one repair in a separate copy. A second AI must review it. Stop the watch in Proposals. Merging requires a separate decision.
        {(!reviewer || !view.checks.length) && " This needs two available AIs and a project check."}</p>}
      {stale && <p role="status" className="evolve-whole kit-note">The selected item changed. Choose a current item to continue.</p>}
      {selected?.source === "checks" && selected.detail && <div className="evolve-whole">
        <strong>Watchdog draft</strong>
        <p>{selected.detail}</p>
        <p className="kit-note">Based on check names only. This draft stays local until you approve the request in chat.</p>
      </div>}
      {!picked && <label className="evolve-whole">In your words<input data-autofocus maxLength={200} value={own} onChange={(event) => setOwn(event.target.value)} /></label>}
      <label>Written by<select value={writerReady ? writer : ""} disabled={asking || !view.ready.length} onChange={(event) => setWriter(event.target.value)}>
        {!writerReady && <option value="" disabled>Choose a writer</option>}
        {view.ready.map((id) => <option key={id} value={id}>{nameOf(id)}</option>)}
      </select></label>
      {!writerReady && <p className="kit-note evolve-whole" role="status">
        {!view.ready.length ? "No writer is available right now." : writer ? `${nameOf(writer)} is unavailable. Choose another writer.` : "Choose an available writer."}
      </p>}
      <p className="kit-note evolve-whole">{writerReady && (reviewer ? `${nameOf(reviewer)} reviews it.` : "No second AI can answer now, so nobody would review it.")} {view.checks.length ? `It has to pass ${view.checks.map((check) => `“${check}”`).join(", ")}.` : "This project has no checks that Consilium knows."}</p>
      {error && <p className="kit-error evolve-whole" role="alert">{error}</p>}
      <div className="kit-row evolve-whole"><button type="submit" className="btn primary" disabled={blocked}>Ask to start</button><span className="kit-note">You approve what is sent and what runs on a card in the chat.</span></div>
    </form>
  );
}

export function ProposalsPanel({ ctx, onClose }: PanelProps) {
  const { conversation, agents } = ctx, { on } = useCapability("update_proposals");
  const { data, error, refresh } = useEngine(() => proposalsView({ conversation }), "update-proposals/changed", [conversation]);
  const [tab, setTab] = useState<"list" | "new">("list");
  useEffect(() => { void refresh(); }, [on, refresh]);
  const nameOf = (id: string) => agents.find((agent) => agent.id === id)?.name ?? id;
  const list = data?.proposals ?? [];
  const draft = on && data?.subjects.find((subject) => subject.source === "checks" && subject.detail);
  return (
    <Dialog size="wide" title="Proposed updates" note="One small change at a time, with the evidence for it, tried and reviewed apart from your files." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="update_proposals" />
      {error && <p className="kit-error" role="alert">{error}</p>}
      {draft && tab === "list" && <div className="kit-row">
        <span>{draft.title}</span>
        <button type="button" className="btn" onClick={() => setTab("new")}>Review watchdog draft</button>
      </div>}
      <Tabs label="Proposals" tabs={[{ id: "list", label: "Proposals", badge: list.length || undefined }, { id: "new", label: "New proposal" }]} value={tab} onChange={setTab}>
        {tab === "new"
          ? !on ? <EmptyState title="It is off.">Turn it on above. Even then nothing is sent or run before you approve it.</EmptyState>
            : !data ? null : data.problem || !conversation ? <EmptyState title="There is no project to work on.">{data.problem ?? "Open a conversation first."}</EmptyState>
              : <Ask view={data} conversation={conversation} nameOf={nameOf} ctx={ctx} onClose={onClose} />
          : list.length ? <div className="evolve-parts">{list.map((one) => <One key={one.id} one={one} nameOf={nameOf} ctx={ctx} onClose={onClose} onChanged={() => void refresh()} />)}</div>
            : data && <EmptyState title="Nothing was proposed yet." action={<button type="button" className="btn" onClick={() => setTab("new")}>New proposal</button>}>Start from a failing check or an open entry of the project's list.</EmptyState>}
      </Tabs>
    </Dialog>
  );
}
