import { useEffect, useRef, useState } from "react";
import { supportedSourceExtensions } from "../scripts/source-outline.mjs";
import { formatDiagnostic, validateSelection, type DraftFile, type SourceIssue, type SourceReport } from "../scripts/source-diagnostics.mjs";
import { createDiagnosticQueue } from "./source-diagnostic-queue.mjs";

const ACCEPT = [...supportedSourceExtensions].join(",");

export default function SourceDiagnostics({ copyText }: { copyText: (text: string) => Promise<void> }) {
  const [drafts, setDrafts] = useState<DraftFile[]>([]);
  const [index, setIndex] = useState(0);
  const [report, setReport] = useState<SourceReport>();
  const [busy, setBusy] = useState<"reading" | "checking" | "">("");
  const [live, setLive] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const generation = useRef(0);
  const draft = drafts[index];
  const [checks] = useState(() => createDiagnosticQueue(
    () => new Worker(new URL("./source-outline.worker.ts", import.meta.url), { type: "module" }),
    (result) => {
      setBusy("");
      if ("error" in result) setError(result.error);
      else setReport(result);
    },
  ));

  useEffect(() => () => {
    generation.current++;
    checks.cancel();
  }, [checks]);

  function cancel() {
    generation.current++;
    checks.cancel();
    setBusy("");
    setLive(false);
  }

  function invalidate() {
    generation.current++;
    setError("");
    setMessage("");
    setReport(undefined);
  }

  async function select(files: File[]) {
    if (!files.length) return;
    checks.cancel();
    invalidate();
    const current = generation.current;
    setBusy("reading");
    try {
      validateSelection(files);
      const next = await Promise.all(files.map(async file => {
        const text = await file.text();
        if (text.includes("\0")) throw new Error("Choose text files only.");
        // A textarea normalizes line endings. Use its character offsets in the checker too.
        return { name: file.name, text: text.replace(/\r\n?/g, "\n") };
      }));
      if (generation.current !== current) return;
      setDrafts(next);
      setIndex(0);
      if (live) check(next);
      else setBusy("");
    } catch (failure) {
      if (generation.current !== current) return;
      setBusy("");
      setError(String(failure));
    }
  }

  function check(files: DraftFile[], debounce = false) {
    invalidate();
    setBusy("checking");
    checks.check(files, debounce);
  }

  function locate(issue: SourceIssue) {
    setIndex(issue.index);
    const current = generation.current;
    window.requestAnimationFrame(() => {
      if (generation.current !== current) return;
      editor.current?.focus();
      editor.current?.setSelectionRange(issue.start, issue.start + issue.length);
    });
  }

  async function copy() {
    if (!report) return;
    const current = generation.current;
    const summary = report.issues.map(formatDiagnostic);
    if (report.omitted) summary.push(report.omitted + " additional issues omitted.");
    try {
      await copyText(summary.join("\n"));
      if (generation.current === current) setMessage("Diagnostics copied.");
    } catch {
      if (generation.current === current) setError("Could not copy diagnostics.");
    }
  }

  return (
    <details className="small" onToggle={event => {
      if (!event.currentTarget.open) cancel();
    }}>
      <summary>JavaScript and TypeScript diagnostics</summary>
      <p className="muted small">Check up to 16 files from one folder, 1 MiB total. The local TypeScript language service
        uses browser types and selected files only. Unselected imports may be flagged. No code runs and drafts stay in memory.</p>
      <input type="file" multiple accept={ACCEPT} aria-label="Files for diagnostics" disabled={busy === "reading"}
        onChange={event => { void select(Array.from(event.target.files ?? [])); event.target.value = ""; }} />
      {draft && <>
        <label className="row gap-sm">
          <input type="checkbox" checked={live} disabled={busy === "reading"} onChange={event => {
            if (!event.target.checked) return cancel();
            setLive(true);
            check(drafts);
          }} />
          Check as I type
        </label>
        <label className="field">
          Draft
          <select value={index} onChange={event => setIndex(Number(event.target.value))}>
            {drafts.map(({ name }, i) => <option value={i} key={name}>{name}</option>)}
          </select>
        </label>
        <textarea ref={editor} aria-label="Source draft" rows={8} spellCheck={false} wrap="off"
          style={{ width: "100%", boxSizing: "border-box", fontFamily: "monospace", resize: "vertical" }}
          value={draft.text} disabled={busy === "reading"} onChange={event => {
            const text = event.target.value;
            const next = drafts.map((item, i) => i === index ? { ...item, text } : item);
            setDrafts(next);
            if (live) check(next, true);
            else {
              if (busy) cancel();
              invalidate();
            }
          }} />
      </>}
      <div className="row wrap gap-sm">
        {busy ? <button type="button" className="btn small" onClick={cancel}>Cancel</button> :
          draft && <button type="button" className="btn small" onClick={() => check(drafts)}>Check files</button>}
        {draft && <button type="button" className="btn small ghost" onClick={() => {
          cancel();
          invalidate();
          setDrafts([]);
        }}>Clear drafts</button>}
        {!!report?.issues.length && <button type="button" className="btn small ghost" onClick={() => void copy()}>Copy diagnostics</button>}
      </div>
      {error && <p role="alert">{error}</p>}
      {(busy || message) && <p role="status">{busy === "reading" ? "Reading files…" : busy ? "Checking syntax and types…" : message}</p>}
      {report && <>
        <p role="status">{report.issues.length
          ? "Issues found in selected files: " + (report.issues.length + report.omitted) + ". Select a message to locate it."
          : "No syntax or type errors found in the selected files."}</p>
        <div style={{ maxHeight: 240, overflow: "auto" }}>
          {report.issues.map((issue, i) => (
            <button type="button" key={i} className="btn small ghost" onClick={() => locate(issue)}
              style={{ display: "block", width: "100%", height: "auto", textAlign: "left", whiteSpace: "normal", overflowWrap: "anywhere" }}>
              {formatDiagnostic(issue)}
            </button>
          ))}
        </div>
        {!!report.omitted && <p>{report.omitted} additional issues omitted.</p>}
      </>}
    </details>
  );
}
