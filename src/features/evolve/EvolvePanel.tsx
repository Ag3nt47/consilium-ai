import { useEffect, useMemo, useState, type FormEvent } from "react";
import { dateAndTime, num } from "../../fmt";
import { useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Graph, Section, Tabs, type Column } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { askEvolve, askEvolveMerge, evolveFiles, evolvePatch, evolveView, removeEvolve, said, stopEvolve, type EvolveView } from "./api";
import { Changes } from "./Changes";
import { gain, measured, planProblem, trialInputs, runState, tree, type Candidate, type Plan, type Run } from "./runs.mjs";

type NameOf = (id: string) => string;

function RunView({ run, nameOf, ctx, onClose, onChanged }: { run: Run; nameOf: NameOf; ctx: FeatureContext; onClose: () => void; onChanged: () => void }) {
  const [error, setError] = useState(""), [removing, setRemoving] = useState(false), [selected, setSelected] = useState<string | null>(null);
  const state = runState(run), { nodes, edges } = useMemo(() => tree(run), [run]);
  const columns = useMemo<Column<Candidate>[]>(() => [
    { id: "number", label: "Change", figure: true, sort: (one) => one.number, render: (one) => (one.number ? `#${one.number}` : "Start") },
    { id: "idea", label: "What it does", render: (one) => <><span className="evolve-idea">{one.idea || "It named no idea."}</span>{one.why && <span className="evolve-why">{one.why}</span>}</> },
    { id: "by", label: "By", sort: (one) => one.by, render: (one) => (one.by ? nameOf(one.by) : one.made === "combined" ? "Joined by Git" : "") },
    { id: "score", label: run.plan.reading === "time" ? "Time" : "Score", figure: true, sort: (one) => one.score?.value ?? null, render: (one) => measured(one.score, run.plan.reading) },
  ], [run.plan.reading, nameOf]);
  const act = (work: Promise<unknown>, then?: () => void) => work.then(() => { setError(""); then?.(); onChanged(); }, (reason) => setError(said(reason)));
  const [start, best] = run.proof ?? [];
  return (
    <div className="evolve-parts">
      <Section title={run.plan.goal} actions={<Badge tone={state.tone}>{state.text}</Badge>}
        note={`${dateAndTime(run.started)}. Measured by “${run.plan.measure}”, ${run.plan.better} is better. ${run.checks.length ? `Checked by ${run.checks.map((check) => `“${check}”`).join(", ")}.` : "The project has no checks that Consilium knows."}${run.tokens ? ` ${num(run.tokens)} tokens.` : ""}`}>
        {run.state === "running" && <div className="kit-row"><p role="status">{run.doing}</p><button type="button" className="btn" onClick={() => void act(stopEvolve({ id: run.id }))}>Stop</button></div>}
        {run.why && <p>{run.why}</p>}
        {start && best && <p><strong>{measured(best, run.plan.reading)}</strong> where the start measured {measured(start, run.plan.reading)}: {gain(start.value, best.value, run.plan.better)}. Both were measured again, turn about, before this was believed.</p>}
        {run.commit && <Changes key={`${run.id}:${run.commit}:${run.state}`} title={run.plan.goal} commit={run.commit}
          read={() => evolvePatch({ id: run.id })} askMerge={run.state === "ready" ? () => askEvolveMerge({ id: run.id }) : undefined}
          onRequested={() => { ctx.toast("The card is in the chat."); onClose(); }} />}
        {run.state === "ready" && <div className="kit-row"><button type="button" className="btn primary" onClick={() => void act(askEvolveMerge({ id: run.id }), () => { ctx.toast("The card is in the chat."); onClose(); })}>Ask to merge it</button>
          <span className="kit-note">A card with the exact commits comes to the chat.</span></div>}
        {error && <p className="kit-error" role="alert">{error}</p>}
      </Section>
      {run.candidates.length > 1 && <Section title="Where each change came from"><Graph label="The changes and what they came from" nodes={nodes} edges={edges} selected={selected} onSelect={setSelected} /></Section>}
      <Section title="Every change tried">
        <DataTable caption="Changes tried in this run" columns={columns} rows={selected ? run.candidates.filter((one) => String(one.number) === selected) : run.candidates} rowKey={(one) => String(one.number)} firstSort={{ column: "number", direction: "ascending" }} empty="The start is being measured." />
        {selected && <button type="button" className="btn ghost" onClick={() => setSelected(null)}>Show all of them</button>}
      </Section>
      {run.state !== "running" && (removing
        ? <ApprovalRow title="Take this run off the list?" why={run.state === "ready" ? "Its branch is deleted with it, and the change is gone." : "What it tried and measured is gone."} risk="high" approve="Remove" deny="Keep it" onOnce={() => removeEvolve({ id: run.id }).then(onChanged, (reason) => { throw new Error(said(reason)); })} onDeny={() => setRemoving(false)} />
        : <button type="button" className="btn ghost evolve-end" onClick={() => setRemoving(true)}>Remove this run</button>)}
    </div>
  );
}

function NewRun({ view, conversation, nameOf, ctx, onClose }: { view: EvolveView; conversation: string; nameOf: NameOf; ctx: FeatureContext; onClose: () => void }) {
  const [plan, setPlan] = useState<Plan>({ goal: "", files: [], measure: "", reading: "score", better: "lower", rounds: 3, children: 3, agents: view.ready.slice(0, 2) });
  const [file, setFile] = useState(""), [error, setError] = useState(""), [asking, setAsking] = useState(false);
  const overlap = trialInputs(plan.files, plan.measure, view.checks);
  const { data: files } = useEngine(() => evolveFiles({ conversation }), undefined, [conversation]);
  const set = (change: Partial<Plan>) => setPlan((now) => ({ ...now, ...change }));
  const add = () => {
    const name = file.trim();
    if (!name) return;
    if (files && !files.includes(name)) { setError(`“${name}” is not one of the project's committed files.`); return; }
    setError("");
    if (!plan.files.includes(name)) set({ files: [...plan.files, name] });
    setFile("");
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const problem = planProblem(plan);
    if (problem) { setError(problem); return; }
    setAsking(true);
    askEvolve({ conversation, plan }).then(() => { ctx.toast("The card is in the chat. Nothing runs before you approve it."); onClose(); }, (reason) => { setError(said(reason)); setAsking(false); });
  };
  return (
    <form className="evolve-form" onSubmit={submit}>
      <label className="evolve-whole">What should get better
        <input data-autofocus maxLength={240} value={plan.goal} onChange={(event) => set({ goal: event.target.value })} placeholder="Resize an image in less time" /></label>
      <fieldset className="evolve-whole"><legend>Files that may change, at most four</legend>
        {plan.files.length > 0 && <ul className="evolve-files">{plan.files.map((name) => <li key={name}>{name}<button type="button" className="btn ghost" aria-label={`Leave out ${name}`} onClick={() => set({ files: plan.files.filter((other) => other !== name) })}>Remove</button></li>)}</ul>}
        {plan.files.length < 4 && <div className="evolve-add"><input list="evolve-known" aria-label="A file of the project" value={file} onChange={(event) => setFile(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); add(); } }} placeholder="src/…" />
          <datalist id="evolve-known">{(files ?? []).slice(0, 2_000).map((name) => <option key={name} value={name} />)}</datalist><button type="button" className="btn" onClick={add}>Add</button></div>}
      </fieldset>
      <label className="evolve-whole">Command that measures it
        <input spellCheck={false} value={plan.measure} onChange={(event) => set({ measure: event.target.value })} placeholder="node bench/resize.mjs" /></label>
      <label>What counts
        <select value={plan.reading} onChange={(event) => { const reading = event.target.value as Plan["reading"]; set(reading === "time" ? { reading, better: "lower" } : { reading }); }}>
          <option value="score">The number after “SCORE:” in its output</option><option value="time">The time it takes</option></select></label>
      <label>Better is
        <select value={plan.better} disabled={plan.reading === "time"} onChange={(event) => set({ better: event.target.value as Plan["better"] })}><option value="lower">Lower</option><option value="higher">Higher</option></select></label>
      <label>Rounds<input type="number" min={1} max={6} value={plan.rounds} onChange={(event) => set({ rounds: Math.min(6, Math.max(1, Math.round(Number(event.target.value)) || 1)) })} /></label>
      <label>Changes in each round<input type="number" min={1} max={6} value={plan.children} onChange={(event) => set({ children: Math.min(6, Math.max(1, Math.round(Number(event.target.value)) || 1)) })} /></label>
      <fieldset className="evolve-whole"><legend>AIs that write the changes, in turn. They are sent the files above.</legend>
        <div className="evolve-choice">{view.ready.map((id) => <label key={id}><input type="checkbox" checked={plan.agents.includes(id)} onChange={(event) => set({ agents: event.target.checked ? [...plan.agents, id] : plan.agents.filter((other) => other !== id) })} />{nameOf(id)}</label>)}</div>
        {!view.ready.length && <p className="kit-note">No AI can answer now.</p>}</fieldset>
      <p className="kit-note evolve-whole">{view.checks.length ? `Each change also has to pass ${view.checks.map((check) => `“${check}”`).join(", ")}.` : "This project has no checks that Consilium knows, so only the measurement decides. A change could then break something nobody notices."} Up to {num(plan.rounds * plan.children)} changes, tried one after another.</p>
      {overlap.length > 0 && <p role="status" className="kit-note evolve-whole">
        Review {overlap.join(", ")} before starting. These files may define a check or measurement.
        Keep the scoring code outside the files the AIs can edit.
      </p>}
      {error && <p className="kit-error evolve-whole" role="alert">{error}</p>}
      <div className="kit-row evolve-whole"><button type="submit" className="btn primary" disabled={asking}>Ask to start</button><span className="kit-note">You approve the exact commands on a card in the chat.</span></div>
    </form>
  );
}

export function EvolvePanel({ ctx, onClose }: PanelProps) {
  const { conversation, agents } = ctx, { on } = useCapability("evolve_code");
  const { data, error, refresh } = useEngine(() => evolveView({ conversation }), "evolve/changed", [conversation]);
  const [tab, setTab] = useState<"runs" | "new">("runs"), [shown, setShown] = useState<string | null>(null);
  const nameOf = useMemo<NameOf>(() => (id) => agents.find((agent) => agent.id === id)?.name ?? id, [agents]);
  useEffect(() => { void refresh(); }, [on, refresh]);
  const runs = data?.runs ?? [], run = runs.find((one) => one.id === shown) ?? runs[0];
  return (
    <Dialog size="wide" title="Trial and measurement" note="Many small changes, tried in a copy of the project. Only what measures better is kept." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="evolve_code" />
      {error && <p className="kit-error" role="alert">{error}</p>}
      <Tabs label="Runs" tabs={[{ id: "runs", label: "Runs", badge: runs.length || undefined }, { id: "new", label: "New run" }]} value={tab} onChange={setTab}>
        {tab === "new"
          ? !on ? <EmptyState title="It is off.">Turn it on above. Even then nothing runs before you approve it.</EmptyState>
            : !data ? null : data.problem || !conversation ? <EmptyState title="There is no project to work on.">{data.problem ?? "Open a conversation first."}</EmptyState>
              : <NewRun view={data} conversation={conversation} nameOf={nameOf} ctx={ctx} onClose={onClose} />
          : run ? <>
            {runs.length > 1 && <label className="kit-row">Run <select value={run.id} onChange={(event) => setShown(event.target.value)}>{runs.map((one) => <option key={one.id} value={one.id}>{dateAndTime(one.started)}: {one.plan.goal}</option>)}</select></label>}
            <RunView key={run.id} run={run} nameOf={nameOf} ctx={ctx} onClose={onClose} onChanged={() => void refresh()} />
          </> : data && <EmptyState title="Nothing was tried yet." action={<button type="button" className="btn" onClick={() => setTab("new")}>New run</button>}>Name a few files and a command that measures them. The AIs do the trying.</EmptyState>}
      </Tabs>
    </Dialog>
  );
}
