import { useCallback, useEffect, useState } from "react";
import { api, onOllama, type OllamaDiagnosis, type OllamaDown } from "./api";
import { helpRequest, ollamaCard, type OllamaAction } from "./ollama-card.mjs";
import "./ollama-card.css";

/**
 * Asks what to do when Ollama stops while a local AI needs it. It sits in a corner and takes no
 * keyboard focus: the person may be typing. Nothing happens until they choose.
 */
export function OllamaCard({ conversation, onChanged, onAsk }: {
  conversation: string | null;
  onChanged: () => void | Promise<void>;
  /** Sends the request for help to the AIs being asked; rejects when it was not sent. */
  onAsk: ((text: string) => Promise<unknown>) | null;
}) {
  const [down, setDown] = useState<OllamaDown | null>(null);
  const [found, setFound] = useState<OllamaDiagnosis | null>(null);
  const [working, setWorking] = useState("");
  const [problem, setProblem] = useState("");

  const take = useCallback((next: OllamaDown | null) => {
    setDown((before) => {
      if (!next || before?.since !== next.since) setProblem("");
      if (!next || before?.since !== next.since || before.running !== next.running) setFound(null);
      return next;
    });
  }, []);
  useEffect(() => {
    let live = true;
    let heard = false;
    const stop = onOllama((next) => { heard = true; if (live) take(next); });
    // An event is newer than this read, whichever arrives first.
    api.ollamaDown().then((next) => { if (live && !heard) take(next); }, () => undefined);
    return () => { live = false; void stop.then((unlisten) => unlisten()); };
  }, [take]);

  if (!down) return null;
  const card = ollamaCard(down);

  async function act(label: string, work: () => Promise<unknown>) {
    if (working) return;
    setWorking(label);
    setProblem("");
    try { await work(); } catch (error) { setProblem(String(error)); } finally { setWorking(""); }
  }
  const answers: Record<OllamaAction, () => Promise<void>> = {
    restart: () => act("Starting Ollama…", async () => {
      try {
        const failed = await api.ollamaRestart(conversation);
        if (failed.length) setProblem(failed.join(" "));
        else setDown(null);
      } finally { await onChanged(); }
    }),
    off: () => act("Switching off…", async () => { await api.ollamaKeepOff(conversation); setDown(null); await onChanged(); }),
    diagnose: () => act("Looking…", async () => setFound(await api.ollamaDiagnose())),
  };

  return (
    <section className="genui-card ollama-card" role="region" aria-label={card.title}>
      <header className="genui-head">
        <span className="genui-type">Local AI</span>
        <span className="genui-title">{card.title}</span>
        <button type="button" className="genui-pin" disabled={Boolean(working)} data-chat-hint="Closes this until Ollama has run and stopped again."
          onClick={() => void act("Closing…", async () => { await api.ollamaClose(); setDown(null); })}>Not now</button>
      </header>
      <div className="genui-body">
        <div role="status">{working || card.text}</div>
        {problem && <div className="genui-error" role="alert">{problem}</div>}
        {found && (
          <div className="ollama-found">
            <dl className="genui-facts">{found.facts.map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>
            <ol>{found.steps.map((step, index) => <li key={index}>{step}</li>)}</ol>
            {found.log.length > 0 && <><small>The last errors in Ollama's log</small><pre className="genui-command">{found.log.join("\n")}</pre></>}
          </div>
        )}
        <div className="genui-actions">
          {card.actions.map((action) => (
            <button key={action.id} type="button" className={`btn small-btn ${action.main ? "genui-primary" : ""}`} disabled={Boolean(working)}
              onClick={() => void answers[action.id]()}>{action.id === "diagnose" && found ? "Look again" : action.label}</button>
          ))}
          {found && onAsk && (
            <button type="button" className="btn small-btn" disabled={Boolean(working)} data-chat-hint="Sends what was found to the AIs you are asking in this conversation."
              onClick={() => void act("Asking…", async () => { await onAsk(helpRequest(down, found)); })}>Ask the AIs</button>
          )}
        </div>
        {!down.running && down.installed && <small className="genui-caveat">An Ollama started from here stops when Consilium closes.</small>}
      </div>
    </section>
  );
}
