import { useEffect, useRef, useState } from "react";
import { dateAndTime } from "../../fmt";
import { sentence, useEngine, useSignal } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Section, Switch } from "../kit";
import type { FeatureContext, PanelProps } from "../registry";
import { forget, prepare, run, stop, takeOver, view, type Changed, type Ran, type Report, type Shown, type View } from "./api";
import { diffLines, ended, limits, outcome, reportText, size } from "./rehearsal.mjs";

const STEPS: Record<string, string> = { copy: "Copying the project", before: "Running the check before the change", change: "Making the change on the copy", compare: "Comparing the files", after: "Running the check after the change" };

export function Panel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("rehearsal");
  const { data, error, refresh } = useEngine(() => view({ conversation: ctx.conversation }), "rehearsal/changed", [ctx.conversation]);
  return (
    <Dialog title="Rehearse a change" size="wide" onClose={onClose} note="The change is made on a copy of the project. The real files stay as they are until you take the outcome over.">
      {!on && <CapabilitySwitch id="rehearsal" />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {on && data && (data.workspace && ctx.conversation
        ? <Work key={`${ctx.conversation} ${data.workspace}`} ctx={ctx} conversation={ctx.conversation} data={data} refresh={refresh} />
        : <EmptyState title="This conversation has no project.">Choose a project folder for it first. That folder is what gets copied.</EmptyState>)}
    </Dialog>
  );
}

function Work({ ctx, conversation, data, refresh }: { ctx: FeatureContext; conversation: string; data: View; refresh: () => Promise<void> }) {
  const [from, setFrom] = useState(data.offered[0]?.id ?? ""), first = data.offered.find((one) => one.id === from);
  const [lang, setLang] = useState(first?.lang ?? data.shell), [code, setCode] = useState(first?.code ?? "");
  const [check, setCheck] = useState(""), [everything, setEverything] = useState(false);
  const [shown, setShown] = useState<Shown | null>(null), [opened, setOpened] = useState(data.kept[0]?.id ?? "");
  const [error, setError] = useState(""), [busy, setBusy] = useState(""), [step, setStep] = useState("");
  const running = useRef("");
  useEffect(() => () => { if (running.current) void stop({ ticket: running.current }); }, []);
  useSignal("rehearsal/step", (payload) => { const said = payload as { id?: string; step?: string }; if (said.id && said.id === running.current) setStep(said.step ?? ""); });
  const patch = ["diff", "patch", "udiff"].includes(lang);
  const change = (next: () => void) => { next(); setShown(null); setError(""); };
  const choose = (id: string) => change(() => { const one = data.offered.find((offer) => offer.id === id); setFrom(id); setLang(one?.lang ?? data.shell); setCode(one?.code ?? ""); });
  const ready = async () => {
    setError(""); setShown(null); setBusy("prepare");
    try { setShown(await prepare({ conversation, lang, code, check, everything })); } catch (reason) { setError(sentence(reason)); } finally { setBusy(""); }
  };
  const go = async (ticket: string) => {
    setShown(null); setError(""); setStep(""); setBusy("run"); running.current = ticket;
    try { const done = await run({ ticket }); if (done) { await refresh(); setOpened(done.id); } } catch (reason) { setError(sentence(reason) === "stopped" ? "It was stopped, and the copy is deleted." : sentence(reason)); } finally { running.current = ""; setBusy(""); }
  };
  const report = data.kept.find((one) => one.id === opened) ?? data.kept[0];
  return <>
    <Section title="The change">
      {data.offered.length > 0 && (
        <label className="rehearsal-field"><span>From the chat</span>
          <select value={from} disabled={!!busy} onChange={(event) => choose(event.target.value)}>
            {data.offered.map((one) => <option key={one.id} value={one.id}>{one.code.split("\n").find((line) => line.trim() && !line.startsWith("---"))?.slice(0, 90)}</option>)}
            <option value="">Write one here</option>
          </select>
        </label>
      )}
      <textarea className="rehearsal-code" aria-label={patch ? "The patch" : "The command"} spellCheck={false} readOnly={!!busy} value={code} rows={Math.min(14, Math.max(4, code.split("\n").length + 1))} onChange={(event) => change(() => setCode(event.target.value))} />
      <label className="rehearsal-field rehearsal-check"><span>Check that it still works</span>
        <input type="text" spellCheck={false} value={check} readOnly={!!busy} placeholder="for example npm test" onChange={(event) => change(() => setCheck(event.target.value))} /></label>
      <Switch label="Copy what Git ignores too" note="Installed packages and builds. The check may need them, and copying takes longer." on={everything} disabled={!!busy} onChange={(on) => change(() => setEverything(on))} />
      {error && <p className="kit-error" role="alert">{error}</p>}
      {busy === "run" ? (
        <div className="kit-row" role="status"><Badge tone="busy" mark>{STEPS[step] ?? "Waiting for your answer"}</Badge>{step && <button type="button" className="btn ghost" onClick={() => void stop({ ticket: running.current })}>Stop</button>}</div>
      ) : shown ? (
        <div className="rehearsal-ready" role="status">
          <p><strong>{shown.files.toLocaleString("en-US")} files, {size(shown.bytes)}</strong>{shown.history ? ", with the Git history but none of its remotes" : ", without a Git history"}.{shown.links > 0 && ` ${shown.links} links are left out.`}</p>
          {(!patch || check.trim()) && <p>The {patch ? "check" : check.trim() ? "command and the check run" : "command runs"}{patch && " runs"} as you. The copy does not keep {check.trim() && !patch ? "them" : "it"} away from the network or your other folders.</p>}
          {shown.risk && <p><Badge tone="warn" mark>Look twice</Badge> {shown.risk[0].toUpperCase() + shown.risk.slice(1)}.</p>}
          <div className="kit-row"><button type="button" className="btn primary" onClick={() => void go(shown.ticket)}>Rehearse it now</button><button type="button" className="btn ghost" onClick={() => setShown(null)}>Not now</button></div>
        </div>
      ) : <div className="kit-row"><button type="button" className="btn primary" disabled={!code.trim() || !!busy} onClick={() => void ready()}>{busy ? "Counting the files…" : "Get it ready"}</button></div>}
    </Section>
    {report && <Outcome key={report.id} ctx={ctx} report={report} all={data.kept} open={setOpened} refresh={refresh} />}
  </>;
}

function Outcome({ ctx, report, all, open, refresh }: { ctx: FeatureContext; report: Report; all: Report[]; open: (id: string) => void; refresh: () => Promise<void> }) {
  const [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const { tone, badge, text } = outcome(report);
  const act = async (work: () => Promise<unknown>) => { setBusy(true); setError(""); try { await work(); await refresh(); } catch (reason) { setError(sentence(reason)); } finally { setBusy(false); } };
  return (
    <Section title="What came of it" actions={all.length > 1 && <label className="rehearsal-field"><span className="visually-hidden">Which rehearsal</span><select value={report.id} onChange={(event) => open(event.target.value)}>{all.map((one) => <option key={one.id} value={one.id}>{dateAndTime(one.at_ms)}: {outcome(one).badge}</option>)}</select></label>}>
      <div className="rehearsal-outcome" role="status"><Badge tone={tone} mark>{badge}</Badge><p>{text}</p></div>
      <dl className="rehearsal-runs">
        {report.before && <Step name="Check before" ran={report.before} />}
        <Step name="The change" ran={report.change} />
        {report.after && <Step name="Check after" ran={report.after} />}
      </dl>
      {report.files.length > 0 && <div className="rehearsal-files">{report.files.map((file, at) => <File key={file.path} file={file} open={at === 0 || report.files.length < 4} />)}</div>}
      <p className="kit-note">{limits(report)}</p>
      {error && <p className="kit-error" role="alert">{error}</p>}
      <div className="kit-row">
        <button type="button" className="btn primary" onClick={() => { ctx.offerDraft(reportText(report)); ctx.toast("The outcome is in the message box."); }}>Put in the message</button>
        {report.applied ? <Badge tone="good" mark>In the project</Badge>
          : report.files.length > 0 && !report.links_made && <button type="button" className="btn ghost" disabled={busy} onClick={() => void act(() => takeOver({ id: report.id }))}>Make these changes in the project</button>}
        <button type="button" className="btn ghost" disabled={busy} onClick={() => void act(() => forget({ id: report.id }))}>Delete this rehearsal</button>
      </div>
    </Section>
  );
}

function Step({ name, ran }: { name: string; ran: Ran }) {
  return (
    <div><dt>{name}</dt><dd><Badge tone={ran.ok ? "good" : "bad"} mark>{ran.ok && name === "The change" ? "done" : ended(ran)}</Badge> <span className="kit-note">{(ran.took_ms / 1000).toFixed(1)} s</span>
      {ran.output.trim() && <details open={!ran.ok}><summary>What it printed</summary><pre>{ran.output.trim()}</pre></details>}</dd></div>
  );
}

const KIND = { added: ["good", "New"], changed: ["info", "Changed"], removed: ["warn", "Deleted"] } as const;
function File({ file, open }: { file: Changed; open: boolean }) {
  const [tone, said] = KIND[file.kind];
  const head = <><code>{file.path}</code><Badge tone={tone}>{said}</Badge><span className="rehearsal-count"><ins>+{file.more}</ins> <del>−{file.less}</del></span></>;
  if (!file.diff) return <div className="rehearsal-file rehearsal-plain">{head}<span className="kit-note">No text to show, or too long.</span></div>;
  return (
    <details className="rehearsal-file" open={open}><summary>{head}</summary>
      <pre tabIndex={0} aria-label={`Difference in ${file.path}`}>{diffLines(file.diff).map((line, at) => <span key={at} data-kind={line.kind}>{line.text}{"\n"}</span>)}</pre>
    </details>
  );
}
