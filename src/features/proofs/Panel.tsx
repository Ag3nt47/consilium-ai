import { useEffect, useRef, useState } from "react";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Switch } from "../kit";
import type { PanelProps } from "../registry";
import { prepare, run, stop, view, type Language, type Report, type Shown } from "./api";
import { heading, reportText, theoremMark, verdict } from "./proofs.mjs";

type Chosen = { id: string; language: Language; text: string };

export function Panel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("proof_check");
  const { data, error, refresh } = useEngine(() => view({ conversation: ctx.conversation }), "proofs/changed", [ctx.conversation]);
  const [chosen, setChosen] = useState<Chosen | null>(null);
  const written = data?.written ?? [], tools = data?.tools ?? [];
  const none = data !== null && tools.every((tool) => !tool.program);
  const open = chosen ?? (written[0] ? { id: written[0].id, language: written[0].language, text: written[0].text } : { id: "own", language: "lean" as const, text: "" });
  return (
    <Dialog title="Check a proof" size="wide" onClose={onClose} note="The checker on this computer goes through the proof step by step. No AI judges it.">
      {!on && <CapabilitySwitch id="proof_check" />}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {on && data && <>
        <ul className="proof-tools" aria-label="Checkers on this computer">
          {tools.map((tool) => <li key={tool.language}><Badge tone={tool.program ? "good" : "off"} mark>{tool.name}</Badge><span className="kit-note">{tool.program ?? "Not installed"}</span></li>)}
        </ul>
        {none && <EmptyState title="There is no checker on this computer.">Install Lean 4 or Coq the way its makers describe, then open this again. Consilium does not install either of them by itself.</EmptyState>}
        <div className="proof-work">
          <nav className="proof-list" aria-label="Proofs in this conversation">
            {written.map((one) => (
              <button key={one.id} type="button" aria-pressed={open.id === one.id} onClick={() => setChosen({ id: one.id, language: one.language, text: one.text })}>
                <code>{heading(one.text)}</code>
                <span className="kit-row">{one.checked ? <Badge tone={verdict(one.checked).tone}>{verdict(one.checked).badge}</Badge> : <Badge tone="plain">Not checked</Badge>}<span className="kit-note">{ctx.agents.find((agent) => agent.id === one.who)?.name ?? (one.who === "human" ? "You" : one.who)}</span></span>
              </button>
            ))}
            {!written.length && <p className="kit-note">No proof in this conversation yet. Ask an AI for one, or write your own here.</p>}
            <button type="button" aria-pressed={open.id === "own"} onClick={() => setChosen({ id: "own", language: tools.find((tool) => tool.program)?.language ?? "lean", text: "" })}>Write one here</button>
          </nav>
          <Proof key={open.id} ctx={ctx} first={open} earlier={written.find((one) => one.id === open.id)?.checked ?? null} earlierText={written.find((one) => one.id === open.id)?.text ?? ""} there={tools} onChecked={() => void refresh()} />
        </div>
      </>}
    </Dialog>
  );
}

function Proof({ ctx, first, earlier, earlierText, there, onChecked }: { ctx: PanelProps["ctx"]; first: Chosen; earlier: Report | null; earlierText: string; there: { language: Language; name: string; program: string | null }[]; onChecked: () => void }) {
  const [text, setText] = useState(first.text), [language, setLanguage] = useState(first.language), [libraries, setLibraries] = useState(false);
  const [shown, setShown] = useState<Shown | null>(null), [report, setReport] = useState<Report | null>(null);
  const [error, setError] = useState(""), [busy, setBusy] = useState("");
  const running = useRef("");
  // Closed while the checker runs: nobody is left to read the answer, so it is stopped.
  useEffect(() => () => { if (running.current) void stop({ ticket: running.current }); }, []);
  const change = (next: () => void) => { next(); setShown(null); setReport(null); setError(""); };
  const ready = async (withLibraries = libraries) => {
    setError(""); setReport(null); setShown(null); setBusy("prepare");
    try { setShown(await prepare({ conversation: ctx.conversation, language, text, libraries: withLibraries })); } catch (reason) { setError(sentence(reason)); } finally { setBusy(""); }
  };
  const go = async (ticket: string) => {
    setShown(null); setBusy("run"); running.current = ticket;
    try { const done = await run({ ticket }); if (done) { setReport(done); onChecked(); } } catch (reason) { setError(sentence(reason)); } finally { running.current = ""; setBusy(""); }
  };
  const result = report ?? (text === earlierText ? earlier : null);
  const missing = there.some((tool) => tool.language === language && !tool.program);
  return (
    <div className="proof-one">
      <div className="kit-row">
        <label className="proof-language"><span>Written for</span><select value={language} disabled={!!busy} onChange={(event) => change(() => setLanguage(event.target.value as Language))}>{there.map((tool) => <option key={tool.language} value={tool.language}>{tool.name}</option>)}</select></label>
      </div>
      <textarea className="proof-text" aria-label="The proof" spellCheck={false} readOnly={!!busy} value={text} rows={Math.min(18, Math.max(7, text.split("\n").length + 1))} placeholder={"theorem two_plus_two : 2 + 2 = 4 := rfl"} onChange={(event) => change(() => setText(event.target.value))} />
      {error && <p className="kit-error" role="alert">{error}</p>}
      {shown ? <>
        <ApprovalRow title={`Let ${shown.checker} read this proof once?`} exact={[`${shown.program}`, ...shown.libraries.map((dir) => `with ${dir}`), "", text].join("\n")} approve="Check it" deny="Not now"
          why={`${shown.theorems ? `It has ${shown.theorems} named ${shown.theorems === 1 ? "theorem" : "theorems"}.` : "It names no theorem, so the result can only say whether there is a mistake."} The checker works in a folder of its own that is deleted afterwards, for at most 2 minutes.${shown.libraries.length ? " The project's built libraries can run code of their own when they are loaded." : ""}`}
          onOnce={() => go(shown.ticket)} onDeny={() => setShown(null)} />
        {shown.libraries_there > 0 && <Switch label="Use the project's built libraries" note="Only needed when the proof imports one of them." on={libraries} onChange={(on) => { setLibraries(on); void ready(on); }} />}
      </> : (
        <div className="kit-row" role="status">
          {busy === "run" ? <><Badge tone="busy" mark>Checking</Badge><button type="button" className="btn ghost" onClick={() => void stop({ ticket: running.current })}>Stop</button></>
            : <button type="button" className="btn primary" disabled={!text.trim() || !!busy || missing} onClick={() => void ready()}>{result ? "Check it again" : "Check this proof"}</button>}
          {missing && <span className="kit-note">{there.find((tool) => tool.language === language)?.name} is not installed on this computer.</span>}
        </div>
      )}
      {result && !busy && <Result report={result} onUse={() => { ctx.offerDraft(reportText(result)); ctx.toast("The result is in the message box."); }} />}
    </div>
  );
}

function Result({ report, onUse }: { report: Report; onUse: () => void }) {
  const { tone, badge, text } = verdict(report);
  return (
    <Section title="Result" actions={<button type="button" className="btn ghost" onClick={onUse}>Put in the message</button>}>
      <div className="proof-verdict" role="status"><Badge tone={tone} mark>{badge}</Badge><p>{text}</p></div>
      {report.theorems.length > 0 && <>
        <p className="kit-note">Read what each one says. A correct proof of a different statement does not help you.</p>
        <ul className="proof-theorems">
          {report.theorems.map((one) => { const [own, said] = theoremMark[one.verdict] ?? ["warn" as const, one.verdict]; return (
            <li key={one.name}><Badge tone={own}>{said}</Badge><code>{one.says || one.name}</code>
              {one.assumes.length > 0 && <div className="proof-assumes"><span className="kit-note">Takes for granted:</span>{one.assumes.map((axiom) => <code key={axiom}>{axiom}</code>)}</div>}</li>
          ); })}
        </ul>
      </>}
      {report.notes.length > 0 && <ul className="proof-notes" aria-label="Notes of the checker">
        {report.notes.map((note, at) => <li key={at} data-error={note.error || undefined}><strong>{note.line ? `Line ${note.line}` : "Checker"}</strong><pre>{note.text}</pre></li>)}
      </ul>}
      <p className="kit-note">{report.checker}, {(report.took_ms / 1000).toFixed(1)} s.</p>
    </Section>
  );
}
