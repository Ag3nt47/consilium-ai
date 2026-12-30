import { useEffect, useMemo, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { useEngine, useSignal } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, DataTable, Dialog, EmptyState, Switch } from "../kit";
import type { PanelProps } from "../registry";
import { acceptPicture, checkPlan, deleteTest, runTest, saveTest, showWindow, stopBrowser, webView, type Outcome, type Request, type Step } from "./api";
import { STEPS, planOf, rowsOf, type Form } from "./plan.mjs";

const NEW: Form = { rows: [{ kind: "open", a: "http://localhost:5173/", b: "" }, { kind: "expect", a: "", b: "" }, { kind: "shot", a: "front", b: "" }], also: "" };
interface Draft { id: string | null; title: string; form: Form; kept: string }
const blank = (form = NEW, title = ""): Draft => ({ id: null, title, form, kept: `${title}\n${planOf(form)}` });
const sentence = (error: unknown) => (error instanceof Error ? error.message : String(error));
const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;

function Steps({ form, change }: { form: Form; change: (form: Form) => void }) {
  const { rows } = form;
  const put = (at: number, part: Partial<Form["rows"][number]>) => change({ ...form, rows: rows.map((row, i) => (i === at ? { ...row, ...part } : row)) });
  const move = (at: number, by: number) => { const next = [...rows]; [next[at], next[at + by]] = [next[at + by], next[at]]; change({ ...form, rows: next }); };
  return (
    <ol className="web-steps">
      {rows.map((row, at) => {
        const step = STEPS.find((one) => one.kind === row.kind) ?? STEPS[0];
        return (
          // The rows have no name of their own and move as one list.
          <li key={at}>
            <select aria-label={`Step ${at + 1}: what to do`} value={row.kind} onChange={(event) => put(at, { kind: event.target.value, b: "" })}>
              {STEPS.map((one) => <option key={one.kind} value={one.kind}>{one.label}</option>)}
            </select>
            <input aria-label={`Step ${at + 1}: ${step.first}`} placeholder={`${step.first}, such as ${step.hint}`} value={row.a} maxLength={300} onChange={(event) => put(at, { a: event.target.value })} />
            {step.secondLabel && <input className={step.number || step.kind === "size" ? "small" : ""} inputMode={step.number ? "numeric" : undefined} aria-label={`Step ${at + 1}: ${step.secondLabel}`} placeholder={step.secondLabel} value={row.b} maxLength={300} onChange={(event) => put(at, { b: event.target.value })} />}
            <span className="web-order">
              <button type="button" className="btn ghost small-btn" aria-label={`Move step ${at + 1} up`} disabled={!at} onClick={() => move(at, -1)}>↑</button>
              <button type="button" className="btn ghost small-btn" aria-label={`Move step ${at + 1} down`} disabled={at === rows.length - 1} onClick={() => move(at, 1)}>↓</button>
              <button type="button" className="btn ghost small-btn" aria-label={`Remove step ${at + 1}`} disabled={rows.length === 1} onClick={() => change({ ...form, rows: rows.filter((_, i) => i !== at) })}>×</button>
            </span>
          </li>
        );
      })}
    </ol>
  );
}

function Result({ id, outcome, fail }: { id: string; outcome: Outcome; fail: (why: string) => void }) {
  const { report, shots } = outcome;
  const [kept, setKept] = useState<string[]>([]);
  const found = [
    report.outline.wide > 0 && `The content is ${num(report.outline.wide)} wide and runs over the side of the page.`,
    report.outline.unnamed > 0 && `${num(report.outline.unnamed)} ${report.outline.unnamed === 1 ? "control has" : "controls have"} no name a screen reader could say.`,
    report.outline.pictures > 0 && `${num(report.outline.pictures)} ${report.outline.pictures === 1 ? "picture has" : "pictures have"} no description.`,
    ...report.aside, ...report.blocked.map(([place, count]) => `Not reached, because the test does not name it: ${place} (${count}).`),
  ].filter(Boolean) as string[];
  const keep = (name: string) => acceptPicture({ id, name }).then(() => setKept((now) => [...now, name]), (error) => fail(sentence(error)));
  return (
    <section className="web-result" aria-label="The last run">
      <h4 role="status"><Badge tone={report.ok ? "good" : "bad"} mark>{report.ok ? "Passed" : "Failed"}</Badge> {seconds(report.ms)} in {report.browser}</h4>
      <ol>{report.steps.map((step, at) => (
        <li key={at} data-ok={step.ok}><span>{step.words}</span>{step.detail && <small>{step.detail}</small>}<small className="web-time">{seconds(step.ms)}</small></li>
      ))}</ol>
      {report.left > 0 && <p className="kit-note">{report.left} {report.left === 1 ? "step was" : "steps were"} not reached.</p>}
      {shots.length > 0 && <div className="web-shots">{shots.map((shot) => (
        <figure key={shot.name}>
          <div>{shot.before && !kept.includes(shot.name) && <img src={shot.before} alt={`“${shot.name}” as it was kept`} />}<img src={shot.picture} alt={`“${shot.name}” in this run`} /></div>
          <figcaption>{shot.name}{shot.changed === null ? (shot.name === "when it failed" ? "" : ": kept to compare with next time") : shot.before && !kept.includes(shot.name)
            ? <>: {(shot.changed * 100).toFixed(1)}% changed. Kept on the left, new on the right. <button type="button" className="btn small-btn" onClick={() => void keep(shot.name)}>This is right now</button></> : ": looks the same as the kept one"}</figcaption>
        </figure>
      ))}</div>}
      {report.errors.length > 0 && <><h4>Errors in the page</h4><ul className="web-errors">{report.errors.map((error, at) => <li key={at}>{error}</li>)}</ul></>}
      {found.length > 0 && <><h4>Noticed</h4><ul>{found.map((one) => <li key={one}>{one}</li>)}</ul></>}
      {report.requests.length > 0 && <DataTable<Request> caption="Requests the page made" rows={report.requests} rowKey={(one) => `${report.requests.indexOf(one)}`} height="14rem" columns={[
        { id: "method", label: "Method", render: (one) => one.method },
        { id: "address", label: "Address", sort: (one) => one.address, render: (one) => one.address },
        { id: "status", label: "Answer", sort: (one) => one.status, render: (one) => one.failed ?? one.status ?? "none yet" },
        { id: "ms", label: "Time", figure: true, sort: (one) => one.ms, render: (one) => (one.ms === null ? "" : `${num(one.ms)} ms`) },
      ]} />}
    </section>
  );
}

export function WebAgentPanel({ ctx, onClose }: PanelProps) {
  const { conversation } = ctx;
  const { data, error, refresh } = useEngine(() => webView({ conversation }), "web_agent/changed", [conversation]);
  const { on } = useCapability("web_agent");
  const [draft, setDraft] = useState<Draft | null>(null);
  const [problem, setProblem] = useState("");
  const [running, setRunning] = useState<string | null>(null);
  const [step, setStep] = useState<Step | null>(null);
  const [results, setResults] = useState<Record<string, Outcome>>({});
  const [tell, setTell] = useState(false);
  useSignal<Step>("web_agent/step", setStep);

  const plan = useMemo(() => (draft ? planOf(draft.form) : ""), [draft]);
  const checked = useEngine<{ steps: string[]; places: string } | { why: string } | null>(
    () => (plan ? checkPlan({ plan }).catch((why) => ({ why: sentence(why) })) : Promise.resolve(null)), undefined, [plan]);
  const says = checked.data;
  const dirty = !!draft && (draft.kept !== `${draft.title}\n${plan}`);
  // What would throw unsaved steps away waits until the person says so.
  const [leaving, setLeaving] = useState<{ go: () => void } | null>(null);
  const leave = (go: () => void) => { if (dirty && !leaving) setLeaving({ go }); else { setLeaving(null); go(); } };
  const open = (id: string, title: string, text: string) => {
    const form = rowsOf(text);
    if (!form) { setProblem("This test was written by something newer and cannot be shown here."); return; }
    setProblem("");
    setDraft({ id, title, form, kept: `${title}\n${planOf(form)}` });
  };
  // The first test is opened when the list arrives, so the panel is never half empty.
  const first = data?.tests[0];
  useEffect(() => { if (first && !draft) open(first.id, first.title, first.plan); }, [first, draft]);

  const save = async (): Promise<string | null> => {
    if (!draft) return null;
    if (!dirty && draft.id) return draft.id;
    setLeaving(null);
    try {
      const id = await saveTest({ id: draft.id, title: draft.title, plan });
      setDraft({ ...draft, id, kept: `${draft.title}\n${plan}` });
      setProblem("");
      void refresh();
      return id;
    } catch (why) { setProblem(sentence(why)); return null; }
  };
  const run = async () => {
    const id = await save();
    if (!id) return;
    setRunning(id); setStep(null); setProblem("");
    try { const outcome = await runTest({ id, tell: tell ? conversation : null }); setResults((all) => ({ ...all, [id]: outcome })); }
    catch (why) { setProblem(sentence(why)); }
    setRunning(null);
    void refresh();
  };
  const remove = async () => {
    if (!draft) return;
    // The list is read first: an old one would open the deleted test again.
    try { if (draft.id) await deleteTest({ id: draft.id }); await refresh(); setLeaving(null); setDraft(null); } catch (why) { setProblem(sentence(why)); }
  };
  const nameOf = (id: string) => ctx.agents.find((agent) => agent.id === id)?.name ?? id;
  const outcome = draft?.id ? results[draft.id] : undefined;
  const live = running && step?.key === `test:${running}` ? step : null;

  return (
    <Dialog title="Browser and web tests" size="full" className="web-agent" onClose={() => leave(onClose)}
      note={data ? (data.browser ? `Uses ${data.browser.name}, in an empty profile without your sign-ins.` : "No Chrome, Edge, Brave or Chromium was found on this computer. Install one of them to use this.") : "Looking for a browser…"}
      footer={<>
        {conversation && <label className="web-tell"><input type="checkbox" checked={tell} onChange={(event) => setTell(event.target.checked)} /> Put the result in this conversation</label>}
        {draft?.id && <button type="button" className="btn ghost" disabled={!!running} onClick={() => void remove()}>Delete test</button>}
        <button type="button" className="btn ghost" disabled={!draft || (!dirty && !!draft.id) || !!running} onClick={() => void save()}>Save</button>
        {running ? <button type="button" className="btn primary" onClick={() => void stopBrowser({ key: `test:${running}` })}>Stop</button>
          : <button type="button" className="btn primary" disabled={!draft || !on || !data?.browser || !says || "why" in says} title={on ? undefined : "Switch the browser on first"} onClick={() => void run()}>Run this test</button>}
      </>}>
      {error && <p className="kit-error" role="alert">{error}</p>}
      {leaving && dirty && <p className="web-leaving" role="alert">The changes to this test are not saved.
        <button type="button" className="btn small-btn" autoFocus onClick={() => setLeaving(null)}>Go on editing</button>
        <button type="button" className="btn ghost small-btn" onClick={() => leave(leaving.go)}>Throw them away</button></p>}
      <div className="web-split">
        <nav aria-label="Tests and plans">
          <button type="button" className="btn web-new" onClick={() => leave(() => { setProblem(""); setDraft(blank()); })}>New test</button>
          {!!data?.tests.length && <section><h4>Your tests</h4>{data.tests.map((test) => (
            <button key={test.id} type="button" aria-current={draft?.id === test.id ? "true" : undefined} onClick={() => { if (draft?.id !== test.id) leave(() => open(test.id, test.title, test.plan)); }}>
              <span>{test.title}</span>
              {running === test.id ? <Badge tone="busy" mark>Running</Badge> : test.last ? <Badge tone={test.last.ok ? "good" : "bad"} mark title={test.last.why || dateAndTime(test.last.ts)}>{test.last.ok ? "Passed" : "Failed"}</Badge> : <Badge>Not run</Badge>}
            </button>
          ))}</section>}
          {!!data?.written.length && <section><h4>Written in this conversation</h4>{data.written.map((one, at) => (
            <button key={at} type="button" onClick={() => leave(() => { const form = rowsOf(one.plan); if (form) { setProblem(""); setDraft(blank(form, `Plan of ${nameOf(one.by)}`)); } })}>
              <span>{nameOf(one.by)}</span><small>{dateAndTime(one.ts)}</small>
            </button>
          ))}</section>}
          {data?.page && <section><h4>Open page</h4><p className="kit-note">{data.page}</p><button type="button" className="btn ghost small-btn" onClick={() => void stopBrowser({ key: conversation })}>Close it</button></section>}
          <CapabilitySwitch id="web_agent" />
          <Switch label="Show the browser’s window while it works" on={!!data?.show} onChange={(show) => void showWindow({ on: show }).then(refresh, (why) => setProblem(sentence(why)))} />
        </nav>
        {draft ? <div className="web-edit">
          <label className="web-title">Name <input value={draft.title} maxLength={100} placeholder="What it makes sure of" onChange={(event) => setDraft({ ...draft, title: event.target.value })} /></label>
          <Steps form={draft.form} change={(form) => setDraft({ ...draft, form })} />
          <div className="web-under">
            <button type="button" className="btn ghost small-btn" disabled={draft.form.rows.length >= 25} onClick={() => setDraft({ ...draft, form: { ...draft.form, rows: [...draft.form.rows, { kind: "click", a: "", b: "" }] } })}>Add a step</button>
            <label>Other places the page needs <input value={draft.form.also} placeholder="cdn.example.com" onChange={(event) => setDraft({ ...draft, form: { ...draft.form, also: event.target.value } })} /></label>
          </div>
          {problem && <p className="kit-error" role="alert">{problem}</p>}
          {says && ("why" in says ? <p className="kit-note web-why" role="status">{says.why}</p> : <p className="kit-note">Can reach only {says.places}. Stops at the first step that fails.</p>)}
          {running && <p className="web-live" role="status">{live ? `Step ${live.at} of ${live.of}: ${live.words}` : "Starting the browser…"}</p>}
          {outcome && !running && <Result key={outcome.report.ms} id={draft.id!} outcome={outcome} fail={setProblem} />}
        </div> : <EmptyState title="No test yet.">Write the steps a person would take, or let an AI write a plan in the chat and keep it from here.</EmptyState>}
      </div>
    </Dialog>
  );
}
