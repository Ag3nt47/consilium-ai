import { useEffect, useRef, useState } from "react";
import { supportedSourceExtensions } from "../scripts/source-outline.mjs";
import { formatDiagnostic, validateSelection, type DraftFile, type SourceIssue, type SourceReport } from "../scripts/source-diagnostics.mjs";
import type { CheckReply, CheckRequest } from "./source-outline.worker";

const ACCEPT = [...supportedSourceExtensions].join(",");
const CACHE_IDLE_MS = 90_000;

export default function SourceDiagnostics({ copyText }: { copyText: (text: string) => Promise<void> }) {
  const [drafts, setDrafts] = useState<DraftFile[]>([]);
  const [index, setIndex] = useState(0);
  const [report, setReport] = useState<SourceReport>();
  const [busy, setBusy] = useState("");
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const worker = useRef<Worker | null>(null);
  const timeout = useRef<number | undefined>(undefined);
  const generation = useRef(0);
  const draft = drafts[index];

  function release() {
    worker.current?.terminate();
    worker.current = null;
    window.clearTimeout(timeout.current);
  }
  function cancel() {
    generation.current++;
    release();
  }
  useEffect(() => cancel, []);

  function invalidate() {
    generation.current++;
    setError("");
    setMessage("");
    setReport(undefined);
  }

  function reset() {
    release();
    invalidate();
    setBusy("");
  }

  async function select(files: File[]) {
    if (!files.length) return;
    reset();
    const current = generation.current;
    setBusy("Reading files…");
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
    } catch (failure) {
      if (generation.current === current) setError(String(failure));
    } finally {
      if (generation.current === current) setBusy("");
    }
  }

  function check() {
    if (!draft || busy) return;
    invalidate();
    window.clearTimeout(timeout.current);
    setBusy("Checking syntax and types…");
    const current = generation.current;
    function finish(result: CheckReply) {
      if (current !== generation.current) return;
      generation.current++;
      window.clearTimeout(timeout.current);
      setBusy("");
      if ("error" in result) {
        release();
        setError(result.error);
      } else {
        // Only a successful check keeps its parser. Do not keep event closures or the
        // draft snapshot from the completed request while the user edits another file.
        const parser = worker.current;
        if (parser) parser.onmessage = parser.onerror = parser.onmessageerror = null;
        timeout.current = window.setTimeout(release, CACHE_IDLE_MS);
        setReport(result);
      }
    }
    try {
      const parser = worker.current ?? new Worker(new URL("./source-outline.worker.ts", import.meta.url), { type: "module" });
      worker.current = parser;
      parser.onmessage = ({ data }: MessageEvent<CheckReply>) => finish(data);
      parser.onerror = parser.onmessageerror = () => finish({ error: "The local checker stopped. Try fewer files." });
      timeout.current = window.setTimeout(() => finish({ error: "The check took over 30 seconds. Try fewer files." }), 30_000);
      parser.postMessage({ drafts } satisfies CheckRequest);
    } catch {
      finish({ error: "Could not start the local checker." });
    }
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
      if (!event.currentTarget.open) {
        cancel();
        setBusy("");
      }
    }}>
      <summary>JavaScript and TypeScript diagnostics</summary>
      <p className="muted small">Check up to 16 files from one folder, 1 MiB total. The local TypeScript language service
        uses browser types and selected files only. Unselected imports may be flagged. No code runs and drafts stay in memory.</p>
      <input type="file" multiple accept={ACCEPT} aria-label="Files for diagnostics" disabled={!!busy}
        onChange={event => { void select(Array.from(event.target.files ?? [])); event.target.value = ""; }} />
      {draft && <>
        <label className="field">
          Draft
          <select value={index} onChange={event => setIndex(Number(event.target.value))}>
            {drafts.map(({ name }, i) => <option value={i} key={name}>{name}</option>)}
          </select>
        </label>
        <textarea ref={editor} aria-label="Source draft" rows={8} spellCheck={false} wrap="off"
          style={{ width: "100%", boxSizing: "border-box", fontFamily: "monospace", resize: "vertical" }}
          value={draft.text} disabled={!!busy} onChange={event => {
            const text = event.target.value;
            invalidate();
            setDrafts(previous => previous.map((item, i) => i === index ? { ...item, text } : item));
          }} />
      </>}
      <div className="row wrap gap-sm">
        {busy ? <button type="button" className="btn small" onClick={reset}>Cancel</button> :
          draft && <>
            <button type="button" className="btn small" onClick={check}>Check files</button>
            <button type="button" className="btn small ghost" onClick={() => { reset(); setDrafts([]); }}>Clear drafts</button>
          </>}
        {!!report?.issues.length && <button type="button" className="btn small ghost" onClick={() => void copy()}>Copy diagnostics</button>}
      </div>
      {error && <p role="alert">{error}</p>}
      {(busy || message) && <p role="status">{busy || message}</p>}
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
