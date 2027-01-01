import { useEffect, useRef, useState } from "react";
import { supportedSourceExtensions } from "../scripts/source-outline.mjs";
import { textOutlineExtensions } from "../scripts/text-outline.mjs";
import type { OutlineReply, OutlineRequest } from "./source-outline.worker";

const ACCEPT = [...supportedSourceExtensions, ...textOutlineExtensions].join(",");

export default function SourceOutline({ copyText }: { copyText: (text: string) => Promise<void> }) {
  const worker = useRef<Worker | null>(null);
  const inFlight = useRef(false);
  const sent = useRef<File | null>(null);
  const [file, setFile] = useState<File>();
  const [scope, setScope] = useState("");
  const [filter, setFilter] = useState("");
  const [running, setRunning] = useState(false);
  const [outline, setOutline] = useState("");
  const [error, setError] = useState("");
  const [copyStatus, setCopyStatus] = useState("");

  useEffect(() => () => {
    worker.current?.terminate();
    worker.current = null;
    inFlight.current = false;
  }, []);

  function clear() {
    setOutline("");
    setError("");
    setCopyStatus("");
  }

  function build() {
    if (!file || inFlight.current) return;
    clear();
    inFlight.current = true;
    setRunning(true);
    const sendFile = !worker.current || sent.current !== file;
    let parser: Worker;
    try {
      parser = worker.current ?? new Worker(new URL("./source-outline.worker.ts", import.meta.url), { type: "module" });
    } catch {
      setError("Could not start the local source parser.");
      inFlight.current = false;
      setRunning(false);
      return;
    }
    worker.current = parser;
    const finish = (discard = false) => {
      if (worker.current !== parser) return;
      if (discard) {
        parser.terminate();
        worker.current = null;
      }
      inFlight.current = false;
      setRunning(false);
    };
    parser.onmessage = ({ data }: MessageEvent<OutlineReply>) => {
      if (worker.current !== parser) return;
      if ("error" in data) {
        setError(data.error);
      } else {
        const summary = [`${JSON.stringify(file.name)} — ${data.rows.length} rows`, ...data.rows];
        if (data.omitted) summary.push(`${data.omitted} additional rows omitted.`);
        setOutline(summary.join("\n"));
      }
      finish("error" in data);
    };
    const failed = () => {
      if (worker.current !== parser) return;
      setError("The local source parser stopped unexpectedly.");
      finish(true);
    };
    parser.onerror = failed;
    parser.onmessageerror = failed;
    const request: OutlineRequest = { ...(sendFile ? { file } : {}), functionName: scope.trim(), filter: filter.trim() };
    try {
      parser.postMessage(request);
      sent.current = file;
    } catch {
      failed();
    }
  }

  async function copy() {
    try {
      await copyText(outline);
      setCopyStatus("Outline copied.");
    } catch {
      setCopyStatus("Could not copy the outline.");
    }
  }

  return (
    <details className="small">
      <summary>Source outline</summary>
      <p className="muted small">List symbols and line ranges from a file up to 1 MiB: JavaScript, TypeScript, Rust, Python, Go, Java, Kotlin, C#, Swift, C, C++, PHP, CSS, shell, PowerShell, TOML and Markdown. Copy the outline into a task or chat. Select a revised JavaScript or TypeScript file with the same name to update its outline incrementally.</p>
      <input type="file" aria-label="Source file" accept={ACCEPT}
        disabled={running} onChange={(event) => {
          const next = event.target.files?.[0];
          if (!next || next.name !== file?.name) {
            worker.current?.terminate();
            worker.current = null;
          }
          sent.current = null;
          setFile(next);
          clear();
        }} />
      <div className="row wrap gap-sm">
        <input aria-label="Top-level function" placeholder="Function or type to look inside (optional)" value={scope}
          disabled={running} onChange={(event) => { setScope(event.target.value); clear(); }} />
        <input aria-label="Symbol filter" placeholder="Symbol filter (optional)" value={filter}
          disabled={running} onChange={(event) => { setFilter(event.target.value); clear(); }} />
      </div>
      <button type="button" className="btn small" disabled={!file || running} onClick={build}>
        {running ? "Building outline…" : "Build outline"}
      </button>
      {error && <p role="alert">{error}</p>}
      {outline && (
        <>
          <pre style={{ whiteSpace: "pre-wrap", maxHeight: 240, overflow: "auto" }}>{outline}</pre>
          <button type="button" className="btn small ghost" onClick={copy}>Copy outline</button>
        </>
      )}
      {copyStatus && <p role="status">{copyStatus}</p>}
    </details>
  );
}
