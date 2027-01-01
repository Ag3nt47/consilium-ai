import { useEffect, useRef, useState } from "react";
import type { FeatureContext } from "../registry";
import { checkDocuments, documentCitation, documentQuote, findDocuments, passages, type DocumentPassage } from "./document-search.mjs";
import { marked } from "./library.mjs";

interface Index { rows: DocumentPassage[]; names: string[]; errors: string[] }
const blank = (): Index => ({ rows: [], names: [], errors: [] });

async function extract(file: File, signal: AbortSignal) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  signal.throwIfAborted();
  if (bytes.length !== file.size) throw Error("The file changed while loading.");
  const blocks = /\.pdf$/i.test(file.name)
    ? await (await import("./pdf-pages")).pdfPages(bytes, signal)
    : await (await import("./docx.mjs")).wordParagraphs(bytes);
  signal.throwIfAborted();
  return passages(file.name, blocks);
}

export function DocumentSearch({ ctx }: { ctx: FeatureContext }) {
  const current = useRef<AbortController | null>(null);
  const [index, setIndex] = useState<Index>(blank);
  const [busy, setBusy] = useState("");
  const [query, setQuery] = useState("");
  const [result, setResult] = useState<{ query: string; hits: DocumentPassage[] } | null>(null);
  const [open, setOpen] = useState(0);
  const [visible, setVisible] = useState(20);
  useEffect(() => () => { current.current?.abort(); current.current = null; }, []);

  function reset() {
    current.current?.abort();
    current.current = null;
    setBusy(""); setIndex(blank()); setQuery(""); setResult(null); setOpen(0); setVisible(20);
  }

  async function load(files: File[]) {
    if (!files.length) return;
    reset();
    const controller = new AbortController();
    current.current = controller;
    const next = blank();
    try {
      checkDocuments(files);
      for (const [i, file] of files.entries()) {
        setBusy("Reading " + (i + 1) + " of " + files.length + " · " + file.name);
        let time = 0;
        try {
          const rows = await Promise.race([
            extract(file, controller.signal),
            new Promise<never>((_, reject) => {
              time = window.setTimeout(() => { reject(Error("Reading timed out.")); controller.abort(); }, 60_000);
            }),
          ]);
          next.rows.push(...rows);
          next.names.push(file.name);
        } catch (error) {
          const why = error instanceof Error ? error.message.slice(0, 180) : "Unreadable document.";
          next.errors.push(file.name + " — " + why);
        } finally { clearTimeout(time); }
        if (controller.signal.aborted) {
          if (i + 1 < files.length) next.errors.push("The remaining files were left out.");
          break;
        }
      }
    } catch (error) {
      next.errors.push(error instanceof Error ? error.message : "Could not read these documents.");
    }
    if (current.current === controller) { setBusy(""); setIndex(next); current.current = null; }
  }
  const hit = result?.hits[open];
  return <section className="library" aria-label="Local document search">
    <p className="kit-note">Search up to eight PDF or Word files on this computer. Each can be up to 10 MiB, with a combined limit of 25 MiB. This temporary selection is cleared when you leave this tab. Only passages you choose go into your draft.</p>
    <div className="kit-row">
      <label className="library-doc-files">Choose PDF or DOCX files
        <input type="file" multiple accept=".pdf,.docx" onChange={(event) => {
          const files = Array.from(event.target.files ?? []);
          event.target.value = "";
          void load(files);
        }} />
      </label>
      {(busy || index.names.length > 0 || index.errors.length > 0) && <button type="button" className="btn ghost" onClick={reset}>{busy ? "Cancel reading" : "Clear documents"}</button>}
    </div>
    <div className="library-said" role="status">{busy || (index.names.length > 0 && <span className="library-path">Ready · {index.names.join(" · ")}</span>)}</div>
    {index.errors.map((error, i) => <p className="kit-error" role="alert" key={i}>{error}</p>)}
    <form role="search" className="library-ask" onSubmit={(event) => {
      event.preventDefault();
      if (!query.trim() || !index.rows.length) return;
      setResult({ query, hits: findDocuments(index.rows, query) }); setOpen(0); setVisible(20);
    }}>
      <input type="search" maxLength={160} aria-label="Search selected documents" placeholder="Words in the same passage" value={query}
        onChange={(event) => { setQuery(event.target.value); setResult(null); }} />
      <button type="submit" className="btn primary" disabled={!query.trim() || !index.rows.length}>Search documents</button>
    </form>
    {result && <p className="kit-note" role="status">{result.hits.length === 1 ? "1 passage" : result.hits.length + " passages"} for “{result.query}”</p>}
    {result && hit && <div className="library-found">
      <div className="library-hits">{result.hits.slice(0, visible).map((row, i) => <button key={i} type="button" className="library-hit" aria-pressed={i === open} onClick={() => setOpen(i)}>
        <span className="library-path">{documentCitation(row)}</span>
        <span className="library-snippet">{row.text.slice(0, 145)}{row.text.length > 145 ? "…" : ""}</span>
      </button>)}
      {result.hits.length > visible && <button type="button" className="btn" onClick={() => setVisible((n) => n + 20)}>Show more</button>}</div>
      <article className="library-reader">
        <strong className="library-path">{documentCitation(hit)}</strong>
        <p className="library-doc-text">{marked(hit.text, result.query).map((part, i) => part.hit ? <mark key={i}>{part.text}</mark> : part.text)}</p>
        <p className="kit-note">Review this excerpt for private details before putting it in a message.</p>
        <button type="button" className="btn primary" onClick={() => { ctx.offerDraft(documentQuote(hit)); ctx.toast("Added this passage and its source to your draft."); }}>Put in the message</button>
      </article>
    </div>}
  </section>;
}
