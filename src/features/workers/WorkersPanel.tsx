import { useEffect, useMemo, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Meter, Section, type Column, type Tone } from "../kit";
import type { PanelProps } from "../registry";
import { actOnJob, startJob, workersView, type Act, type End, type Job, type Status } from "./api";
import { latencies, type Latency } from "./latency.mjs";
import { sameCheckpoint, workerCheckpoint, workerSelection } from "./recovery.mjs";

const STATUS: Record<Status, [Tone, string]> = {
  queued: ["info", "Waiting to start"], running: ["busy", "Working"], paused: ["warn", "Paused"], needs_you: ["warn", "Needs you"], done: ["good", "Done"], stopped: ["off", "Stopped"],
};
const END: Record<End, string> = { working: "working", done: "answered", failed: "failed", stalled: "hung and was ended", cut_off: "cut off" };
const seconds = (ms: number | null) => (ms === null ? "Not measured" : `${(ms / 1000).toFixed(1)} s`);

function JobCard({ job, name, act }: { job: Job; name: string; act: (job: Job, what: Act, answer?: string) => Promise<void> }) {
  const checkpoint = workerCheckpoint(job);
  const [draft, setDraft] = useState<{ job: Job; text: string } | null>(null);
  const answer = draft && sameCheckpoint(draft.job, job) ? draft.text : "";
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");
  const [tone, text] = STATUS[job.status], done = job.steps.filter((step) => step.result !== null).length;
  const ended = job.status === "done" || job.status === "stopped";
  async function press(what: Act) {
    if (busy) return;
    setBusy(true); setFailed("");
    try {
      // The native action compares this checkpoint and mutates the saved job under one
      // write lock. Do not add a separate UI reread here: it can race with that action and
      // cannot make the decision safer.
      await act(job, what, what === "go_on" ? answer : undefined);
      setDraft(null);
    } catch (reason) { setFailed(sentence(reason)); } finally { setBusy(false); }
  }
  return (
    <article className="workers-job">
      <header><h4>{job.title}</h4><Badge tone={tone} mark>{text}</Badge></header>
      <p className="kit-note">{name}, {job.access === "edit" ? "may edit files" : "reads only"}, since {dateAndTime(job.created_at)}</p>
      <Meter label="Steps" value={done} max={job.steps.length} text={`${done} of ${job.steps.length} done`} tone={job.status === "done" ? "good" : "info"} />
      {job.note && <p role={checkpoint ? "alert" : undefined}>{job.note}</p>}
      {job.status === "queued" && job.not_before > Date.now() && <p className="kit-note">Not before {dateAndTime(job.not_before)}.</p>}
      {job.status === "running" && job.beat_at !== null && <p className="kit-note">{job.doing ? `${job.doing}. ` : ""}Last sign of life {Math.max(0, Math.round((Date.now() - job.beat_at) / 1000))} s ago. It is ended and tried again after {job.stall_minutes} minutes without one.</p>}
      {checkpoint && <p className="kit-note" role="status">
        {checkpoint.settling ? "Waiting for the previous attempt to finish saving." :
          checkpoint.number === null ? "All steps have saved results. Go on to finish the job." :
          <>Continue from step {checkpoint.number} of {job.steps.length}. {checkpoint.counted > 0 &&
            <>Continuing resets the attempt count for this step. </>}
            {checkpoint.mayHaveEdits && "Check the project for partial edits before continuing."}</>}
      </p>}
      <details>
        <summary>Steps and results</summary>
        <ol>{job.steps.map((step, index) => (
          <li key={index}>{step.text}
            {step.tries.length > 0 && <div className="kit-note">{step.tries.map((one) => `${one.warm ? "Warm" : "Cold"} start ${END[one.end]}${one.took_ms === null ? "" : ` after ${seconds(one.took_ms)}`}`).join(", then ")}</div>}
            {step.result !== null && <pre tabIndex={0}>{step.result}</pre>}
          </li>
        ))}</ol>
      </details>
      <form className="workers-answer" onSubmit={(event) => { event.preventDefault(); void press("go_on"); }}>
        {checkpoint && <>
          {checkpoint.number !== null && !checkpoint.settling &&
            <input type="text" aria-label={`What you add for ${job.title}`} placeholder="Add something it needs, or leave this empty"
              disabled={busy} value={answer} onChange={(event) => setDraft({ job, text: event.target.value })} />}
          <button type="submit" className="btn primary" disabled={busy || checkpoint.settling}>Go on</button>
        </>}
        {(job.status === "queued" || job.status === "running") && <button type="button" className="btn" disabled={busy} onClick={() => void press("pause")}>Pause</button>}
        {!ended && <button type="button" className="btn ghost" disabled={busy} onClick={() => void press("stop")}>Stop for good</button>}
        {ended && <button type="button" className="btn ghost" disabled={busy} onClick={() => void press("delete")}>Remove from the list</button>}
      </form>
      {failed && <p className="kit-error" role="alert">{failed}</p>}
    </article>
  );
}

export function WorkersPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("workers");
  const { data, error, refresh } = useEngine(() => workersView(), "workers/changed");
  const [title, setTitle] = useState("");
  const [chosen, setChosen] = useState<string | null>(null);
  const [steps, setSteps] = useState("");
  const [stall, setStall] = useState("10");
  const [starting, setStarting] = useState(false);
  const [failed, setFailed] = useState("");
  // The time since the last sign of life goes on by itself.
  const working = data?.jobs.some((job) => job.status === "running" || job.beat_at !== null) ?? false;
  useEffect(() => {
    if (!working) return;
    const timer = window.setInterval(() => void refresh(), 5_000);
    return () => window.clearInterval(timer);
  }, [working, refresh]);
  const nameOf = (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
  const { worker, selected } = workerSelection(data?.workers, chosen);
  if (selected !== chosen) setChosen(selected);
  const list = steps.split(/\n\s*\n/).map((step) => step.trim()).filter(Boolean);
  // A refresh can remove the selected worker or change its access without a select event.
  // Reset both opt-ins before rendering that target, keeping the person's draft intact.
  const target = JSON.stringify([ctx.conversation, ctx.workspace, worker?.id, worker?.may_read, worker?.may_edit, on]);
  const defaults = { target, edit: false, again: false };
  const [options, setOptions] = useState(defaults);
  if (options.target !== target) setOptions(defaults);
  const mayEdit = options.edit && Boolean(worker?.may_edit);
  const ready = on && Boolean(worker?.may_read) && Boolean(ctx.conversation) && list.length > 0 && list.length <= 20;
  const measured = useMemo(() => latencies(data?.jobs ?? []), [data]);
  const columns: Column<Latency>[] = [
    { id: "agent", label: "AI", sort: (row) => row.agent, render: (row) => nameOf(row.agent) },
    { id: "coldFirst", label: "Cold, first sign", figure: true, render: (row) => seconds(row.coldFirst) },
    { id: "warmFirst", label: "Warm, first sign", figure: true, render: (row) => seconds(row.warmFirst) },
    { id: "coldTook", label: "Cold, whole step", figure: true, render: (row) => `${seconds(row.coldTook)} (${row.cold})` },
    { id: "warmTook", label: "Warm, whole step", figure: true, render: (row) => `${seconds(row.warmTook)} (${row.warm})` },
  ];
  async function begin() {
    if (!worker || !ctx.conversation) return;
    setStarting(true); setFailed("");
    try {
      await startJob({ job: { title, agent: worker.id, conversation: ctx.conversation, steps: list, edit: mayEdit, stall_minutes: Number(stall), after_restart: options.again } });
      setTitle(""); setSteps(""); setOptions(defaults);
      await refresh();
    } catch (reason) { setFailed(sentence(reason)); } finally { setStarting(false); }
  }
  async function act(job: Job, what: Act, answer = "") {
    try {
      await actOnJob({ id: job.id, act: what, answer: answer || null, checkpoint: what === "go_on" ? job.checkpoint ?? null : null });
    } finally {
      // Also refresh on a native rejection after the panel's last read.
      await refresh();
    }
  }
  return (
    <Dialog size="wide" title="Workers" note="One AI does a job in steps, beside your conversations. It asks you only when it cannot go on." onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="workers" />
      {error && <p className="kit-error" role="alert">{error}</p>}
      <Section title="Jobs">
        {data && data.damaged > 0 && <p className="kit-error" role="alert">{data.damaged === 1 ? "One job's file is" : `${data.damaged} jobs' files are`} damaged and left as {data.damaged === 1 ? "it is" : "they are"}.</p>}
        {data && !data.jobs.length && <EmptyState title="No jobs yet.">Write the steps below. Each finished step is kept, whatever happens to the next one.</EmptyState>}
        {data?.jobs.map((job) => <JobCard key={job.id} job={job} name={nameOf(job.agent)} act={act} />)}
      </Section>
      <Section title="New job">
        <form className="workers-form" onSubmit={(event) => { event.preventDefault(); if (ready && !starting) void begin(); }}>
          <label className="workers-wide">Name<input type="text" maxLength={80} disabled={starting} value={title} onChange={(event) => setTitle(event.target.value)} /></label>
          <label className="workers-wide">Steps, with an empty line between two of them<textarea rows={5} disabled={starting} value={steps} onChange={(event) => setSteps(event.target.value)} /></label>
          <div className="workers-line">
            <label>Done by <select disabled={starting} value={worker?.id ?? ""} onChange={(event) => setChosen(event.target.value)}>
              {!worker && <option value="" disabled>Choose an AI</option>}
              {data?.workers.map((one) => <option key={one.id} value={one.id} disabled={!one.may_read}>{one.name}{one.may_read ? "" : " (may not read your project)"}</option>)}
            </select></label>
            <label><input type="checkbox" checked={mayEdit} disabled={starting || !worker?.may_edit} onChange={(event) => setOptions({ ...options, edit: event.target.checked })} /> It may edit files in the project folder</label>
          </div>
          <div className="workers-line">
            <label>Ends a run after <input type="number" min={3} max={14} required disabled={starting} value={stall} onChange={(event) => setStall(event.target.value)} /> minutes without a sign of life</label>
            <label><input type="checkbox" checked={options.again} disabled={starting || !worker} onChange={(event) => setOptions({ ...options, again: event.target.checked })} /> Goes on by itself after Consilium restarts</label>
          </div>
          {worker ? <p className="kit-note">It works in the project folder of the open conversation, and says there when it is done. {worker.keeps_sessions ? "Later steps go on with its session, so they start warm." : "This AI cannot keep a session, so each step starts cold and is told what the ones before it brought."}</p> :
            data && <p className="kit-note" role="status">Choose a Council AI with permission to read this project before starting.</p>}
          {!ctx.conversation && <p className="kit-note">Open a conversation first.</p>}
          <div className="kit-row"><button type="submit" className="btn primary" disabled={!ready || starting}>{list.length < 2 ? "Start the job" : `Start ${list.length} steps`}</button></div>
          {failed && <p className="kit-error" role="alert">{failed}</p>}
        </form>
      </Section>
      <Section title="Cold and warm starts">
        <DataTable caption="Middle value of the steps that gave a result, with their number in brackets" columns={columns} rows={measured} rowKey={(row) => row.agent} empty={<EmptyState title="Nothing measured yet.">Each finished step is measured by itself.</EmptyState>} />
      </Section>
    </Dialog>
  );
}
