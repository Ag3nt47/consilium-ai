import { useEffect, useRef, useState } from "react";
import { supportedSourceExtensions, type Declaration, type EditRequest, type OutlineRequest } from "../scripts/source-outline.mjs";
import { textOutlineExtensions } from "../scripts/text-outline.mjs";
import type { OutlineReply } from "./source-outline.worker";

const ACCEPT = [...supportedSourceExtensions, ...textOutlineExtensions].join(",");

function downloadText(filename: string, text: string) {
  const link = document.createElement("a");
  if (!("download" in link)) throw new Error("Downloads are unavailable.");
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
  try {
    link.download = filename;
    link.href = url;
    link.hidden = true;
    document.body.append(link);
    link.click();
  } finally {
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
}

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
  const [name, setName] = useState("");
  const [selection, setSelection] = useState<Declaration>();
  const [fresh, setFresh] = useState("");
  const [preview, setPreview] = useState("");
  const canEdit = file && !scope.trim() && supportedSourceExtensions.has(/\.[^.]+$/.exec(file.name)?.[0]?.toLowerCase() ?? "");

  useEffect(() => () => {
    worker.current?.terminate();
    worker.current = null;
    inFlight.current = false;
  }, []);

  function resetSelection() {
    setSelection(undefined);
    setFresh("");
    setPreview("");
    setError("");
    setCopyStatus("");
  }

  function clear() {
    resetSelection();
    setName("");
    setOutline("");
  }

  function build(edit?: EditRequest) {
    if (!file || inFlight.current) return;
    if (!edit) clear();
    else if (edit.action === "select") resetSelection();
    else {
      setCopyStatus("");
      setError("");
      if (edit.action === "preview") setPreview("");
    }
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
    parser.onmessage = async ({ data }: MessageEvent<OutlineReply>) => {
      if (worker.current !== parser) return;
      if ("error" in data) {
        setError(data.error);
        setPreview("");
      } else if ("original" in data) {
        setSelection(data);
        setFresh(data.original);
      } else if ("replacement" in data) {
        setPreview(data.replacement);
      } else if ("download" in data) {
        try {
          downloadText(data.filename, data.download);
          setCopyStatus(`Download requested for ${data.filename}. The original file is unchanged.`);
        } catch {
          setError("Could not start the download. Use Copy edited file instead.");
        }
      } else if ("copy" in data) {
        try {
          await copyText(data.copy);
          setCopyStatus("Edited file copied. The original file is unchanged.");
        } catch {
          setCopyStatus("Could not copy the edited file.");
        }
      } else {
        const summary = [`${JSON.stringify(file.name)} — ${data.rows.length} rows`, ...data.rows];
        if (data.omitted) summary.push(`${data.omitted} additional rows omitted.`);
        setOutline(summary.join("\n"));
      }
      finish(!edit && "error" in data);
    };
    const failed = () => {
      if (worker.current !== parser) return;
      clear();
      setError("The local source parser stopped unexpectedly.");
      finish(true);
    };
    parser.onerror = failed;
    parser.onmessageerror = failed;
    const request: OutlineRequest = edit ? { edit } : { ...(sendFile ? { file } : {}), functionName: scope.trim(), filter: filter.trim() };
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
      <button type="button" className="btn small" disabled={!file || running} onClick={() => build()}>
        {running && !outline ? "Building outline…" : "Build outline"}
      </button>
      {outline && (
        <>
          <pre style={{ whiteSpace: "pre-wrap", maxHeight: 240, overflow: "auto" }}>{outline}</pre>
          <button type="button" className="btn small ghost" disabled={running} onClick={copy}>Copy outline</button>
          {canEdit && (
            <details>
              <summary>Preview one declaration replacement</summary>
              <p className="muted">Use an exact name such as greet or Widget.draw. The worker checks syntax and boundaries locally. Only Copy edited file places the full source on your clipboard.</p>
              <div className="row wrap gap-sm">
                <input aria-label="Declaration name" placeholder="Exact declaration name" value={name} disabled={running}
                  onChange={(event) => { setName(event.target.value); resetSelection(); }} />
                <button type="button" className="btn small" disabled={running || !name.trim()}
                  onClick={() => build({ action: "select", name: name.trim() })}>Read declaration</button>
              </div>
              {selection && <>
                <p>Original {selection.kind} · {selection.start === selection.end ? `line ${selection.start}` : `lines ${selection.start}–${selection.end}`}</p>
                <pre style={{ whiteSpace: "pre-wrap", maxHeight: 180, overflow: "auto" }}>{selection.original}</pre>
                <label>Replacement (up to 64 KiB)
                  <textarea value={fresh} rows={6} spellCheck={false} disabled={running}
                    style={{ width: "100%", fontFamily: "var(--mono)" }}
                    onChange={(event) => { setFresh(event.target.value); setPreview(""); setError(""); setCopyStatus(""); }} />
                </label>
                <button type="button" className="btn small" disabled={running || !fresh.trim() || fresh === selection.original}
                  onClick={() => build({ action: "preview", revision: selection.revision, fresh })}>Preview replacement</button>
                {preview && <>
                  <p>Checked replacement · {file.name}</p>
                  <p className="muted">Both actions include the whole file, including any private text outside this declaration. The download is a separate UTF-8 text file (.txt).</p>
                  <pre style={{ whiteSpace: "pre-wrap", maxHeight: 180, overflow: "auto" }}>{preview}</pre>
                  <div className="row wrap gap-sm">
                    <button type="button" className="btn small primary" disabled={running}
                      onClick={() => build({ action: "download", revision: selection.revision, fresh })}>Download edited copy</button>
                    <button type="button" className="btn small" disabled={running}
                      onClick={() => build({ action: "copy", revision: selection.revision, fresh })}>Copy edited file</button>
                  </div>
                </>}
              </>}
              {running && <p role="status">Checking the selected source…</p>}
            </details>
          )}
        </>
      )}
      {error && <p role="alert">{error}</p>}
      {copyStatus && <p role="status">{copyStatus}</p>}
    </details>
  );
}
