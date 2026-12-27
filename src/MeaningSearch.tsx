import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, senderName, type AgentInfo } from "./api";
import {
  canAsk, coverageNote, modelChoices, progressText, sizeWords, type MeaningFound, type MeaningHit, type MeaningModel, type MeaningStatus,
} from "./meaning-search.mjs";
import "./meaning-search.css";

/** How often the progress is read while the settings are open. */
const EVERY_MS = 2000;
/** Longer than the word search waits: each question has the model work. */
const ASK_AFTER_MS = 400;

/**
 * The switch for Search by meaning with, under it, the model it uses, how far the index is, and
 * the button that deletes the index. Off unless turned on, and nothing is sent anywhere until a
 * model on this computer is chosen here.
 */
export function MeaningSearchSettings({ on, onSaved, onError }: {
  on: boolean;
  onSaved: (on: boolean) => void;
  onError: (message: string) => void;
}) {
  const [status, setStatus] = useState<MeaningStatus | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [note, setNote] = useState("");
  const deleteButton = useRef<HTMLButtonElement>(null);

  const refresh = useCallback(() => api.meaningStatus().then(setStatus).catch((error) => onError(`Couldn't read the search index: ${error}`)), [onError]);
  useEffect(() => {
    void refresh();
    if (!on) return;
    const timer = window.setInterval(() => {
      // A failed read shows nothing new; it must not repeat an error every two seconds.
      api.meaningStatus().then(setStatus).catch(() => undefined);
    }, EVERY_MS);
    return () => window.clearInterval(timer);
  }, [on, refresh]);

  const change = (next: boolean) => {
    setNote("");
    api.setMeaningSearch(next).then(() => { onSaved(next); void refresh(); }).catch((error) => onError(`Couldn't update setting: ${error}`));
  };
  const pause = (paused: boolean) => {
    api.pauseMeaningIndex(paused).then(refresh).catch((error) => onError(`Couldn't ${paused ? "pause" : "continue"} the indexing: ${error}`));
  };
  const remove = () => {
    setConfirmDelete(false);
    api.deleteMeaningIndex()
      .then(() => { onSaved(false); setNote("The index was deleted and Search by meaning is off. Your conversations were not touched."); return refresh(); })
      .catch((error) => onError(`Couldn't delete the index: ${error}`));
  };

  const kept = (status?.bytes ?? 0) > 0;
  return (
    <>
      <label className="toggle">
        <input type="checkbox" checked={on} onChange={(event) => change(event.target.checked)} />
        Search by meaning (experimental)
      </label>
      <p className="muted small">
        Off unless you turn it on. Searching every conversation also shows messages about the same thing in other words, under the word
        matches. It needs an embedding model running on this computer in Ollama, LM Studio or llama.cpp; Consilium does not download
        one. Your messages go to that model and nowhere else: never to a cloud AI, never to a linked computer. The index stays in
        Consilium's data folder and is never synced or exported.
      </p>
      {(on || kept || note) && (
        <div className="meaning-settings">
          {on && status && (
            <>
              <p className="small" role="status">{progressText(status)}</p>
              {canAsk(status) && status.total > 0 && status.indexed + status.left_out < status.total && (
                <progress max={status.total - status.left_out} value={status.indexed} aria-label="Messages indexed" />
              )}
              {status.left_out > 0 && <p className="muted small">{coverageNote({ ...status, indexed: status.total - status.left_out })}</p>}
              <ModelChoice status={status} onChosen={setStatus} />
            </>
          )}
          {!on && kept && <p className="muted small">An index of {sizeWords(status?.bytes ?? 0)} is kept for when you turn this on again. Messages you delete still leave it.</p>}
          {note && <p className="muted small" role="status">{note}</p>}
          {confirmDelete ? (
            <div className="row" role="alertdialog" aria-label="Delete the index">
              <span className="small">
                Delete the index from this computer{on ? " and turn Search by meaning off" : ""}? Your conversations are not touched. Making it again
                takes the model as long as the first time.
              </span>
              <button type="button" autoFocus className="btn small-btn" onClick={() => { setConfirmDelete(false); window.setTimeout(() => deleteButton.current?.focus()); }}>Keep the index</button>
              <button type="button" className="btn small-btn danger" onClick={remove}>Delete the index</button>
            </div>
          ) : (on || kept) && (
            <div className="row">
              {on && canAsk(status) && (
                <button type="button" className="btn ghost small-btn" onClick={() => pause(status?.phase !== "paused")}>
                  {status?.phase === "paused" ? "Continue indexing" : "Pause indexing"}
                </button>
              )}
              <button ref={deleteButton} type="button" className="btn ghost small-btn" aria-disabled={!kept} onClick={() => { if (kept) setConfirmDelete(true); }}>
                Delete the index…
              </button>
            </div>
          )}
        </div>
      )}
    </>
  );
}

/** The model in use and how to choose another: from what is found, or by its address and name. */
function ModelChoice({ status, onChosen }: { status: MeaningStatus; onChosen: (status: MeaningStatus) => void }) {
  const [open, setOpen] = useState(false);
  const [found, setFound] = useState<MeaningModel[] | null>(null);
  const [looking, setLooking] = useState(false);
  const [picked, setPicked] = useState("");
  const [server, setServer] = useState("http://127.0.0.1:11434");
  const [model, setModel] = useState("");
  const [trying, setTrying] = useState("");
  const [error, setError] = useState("");
  const choosing = open || !status.model;

  const look = useCallback(() => {
    setLooking(true);
    setError("");
    api.findMeaningModels()
      .then((models) => {
        setFound(models);
        const first = models.find((entry) => entry.known);
        setPicked(first ? `${first.server} ${first.model}` : "");
      })
      .catch((cause) => setError(String(cause)))
      .finally(() => setLooking(false));
  }, []);
  useEffect(() => { if (choosing) look(); }, [choosing, look]);

  const use = (at: string, name: string) => {
    if (trying || !name.trim()) return;
    setTrying(name.trim());
    setError("");
    api.chooseMeaningModel(at, name.trim())
      .then((next) => { setOpen(false); onChosen(next); })
      .catch((cause) => setError(String(cause)))
      .finally(() => setTrying(""));
  };

  if (!choosing) {
    return (
      <div className="row">
        <span className="small">Model: <strong>{status.model}</strong> at {status.server}</span>
        <button type="button" className="btn ghost small-btn" onClick={() => setOpen(true)}>Choose another model</button>
      </div>
    );
  }
  const { known, unsure } = modelChoices(found ?? []);
  const choice = [...known, ...unsure].find((entry) => entry.key === picked);
  const option = (entry: MeaningModel & { key: string }) => <option key={entry.key} value={entry.key}>{entry.model} ({entry.program})</option>;
  return (
    <>
      {looking && <p className="muted small" role="status">Looking for models on this computer…</p>}
      {!looking && found && (known.length > 0 || unsure.length > 0) && (
        <div className="row">
          <label className="small">
            Model on this computer
            <select value={picked} onChange={(event) => setPicked(event.target.value)}>
              <option value="">Choose a model</option>
              {known.length > 0 && <optgroup label="Made for this">{known.map(option)}</optgroup>}
              {unsure.length > 0 && <optgroup label="The server does not say">{unsure.map(option)}</optgroup>}
            </select>
          </label>
          <button type="button" className="btn small-btn" aria-disabled={!choice || Boolean(trying)} onClick={() => { if (choice) use(choice.server, choice.model); }}>
            Use this model
          </button>
        </div>
      )}
      {!looking && found && known.length === 0 && (
        <p className="muted small">
          No embedding model was found on this computer. With Ollama, install one by typing <code>ollama pull nomic-embed-text</code> in a
          terminal (about 270 MB). In LM Studio, download an embedding model and start its server. For llama.cpp, start{" "}
          <code>llama-server</code> with an embedding model and <code>--embeddings</code>. Then look again.
        </p>
      )}
      {status.model && <p className="muted small">Another model makes the index again from the start.</p>}
      <div className="row">
        <button type="button" className="btn ghost small-btn" aria-disabled={looking} onClick={() => { if (!looking) look(); }}>Look again</button>
        {status.model && <button type="button" className="btn ghost small-btn" onClick={() => setOpen(false)}>Keep {status.model}</button>}
      </div>
      <details>
        <summary className="small">Give the server's address and the model's name</summary>
        <form className="row" onSubmit={(event) => { event.preventDefault(); use(server, model); }}>
          <label className="small">Address on this computer<input value={server} spellCheck={false} onChange={(event) => setServer(event.target.value)} /></label>
          <label className="small">Model name<input value={model} spellCheck={false} placeholder="nomic-embed-text" onChange={(event) => setModel(event.target.value)} /></label>
          <button type="submit" className="btn small-btn" aria-disabled={!model.trim() || Boolean(trying)}>Use this model</button>
        </form>
      </details>
      {trying && <p className="muted small" role="status">Trying {trying} with a short test text. The first time, its server has to load it.</p>}
      {error && <p className="error small" role="alert">{error}</p>}
    </>
  );
}

/** The messages similar in meaning to `query`, asked for only while the switch is on. */
export function useSimilar(query: string, ready: boolean): { status: MeaningStatus | null; found: MeaningFound | null; asking: boolean } {
  const [status, setStatus] = useState<MeaningStatus | null>(null);
  const [answer, setAnswer] = useState<{ query: string; found: MeaningFound } | null>(null);
  const ask = ready && canAsk(status);

  useEffect(() => {
    // Word search works without any of this, so a failure here only leaves the second group out.
    api.meaningStatus().then(setStatus).catch(() => undefined);
  }, []);
  useEffect(() => {
    if (!ask) return;
    let stale = false;
    const timer = window.setTimeout(() => {
      api.searchByMeaning(query)
        .then((found) => { if (!stale) setAnswer({ query, found }); })
        .catch((error) => { if (!stale && status) setAnswer({ query, found: { hits: [], status, problem: String(error) } }); });
    }, ASK_AFTER_MS);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
    // The status it started with is only the fallback for a failed call.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, ask]);

  // An earlier question's messages are never shown under a newer one.
  const found = ready && answer?.query === query ? answer.found : null;
  return { status: found?.status ?? status, found, asking: ask && !found };
}

/** The second group of the search panel. Nothing at all while the switch is off. */
export function SimilarMessages({ status, found, hits, asking, agents, when, row }: {
  status: MeaningStatus | null;
  found: MeaningFound | null;
  hits: MeaningHit[];
  asking: boolean;
  agents: AgentInfo[];
  when: (ts: number) => string;
  /** Makes a hit a row like the word matches' rows. */
  row: (hit: MeaningHit, at: number, content: ReactNode) => ReactNode;
}) {
  if (!status?.on) return null;
  const coverage = coverageNote(status);
  return (
    <section className="search-similar" aria-label="Similar in meaning" aria-busy={asking}>
      <h3 className="search-similar-head">Similar in meaning</h3>
      {!status.model && <p className="search-similar-note">No model is chosen for this yet. Choose one in Settings, under Search by meaning.</p>}
      {asking && <p className="search-similar-note">Asking {status.model}…</p>}
      {found?.problem && <p className="search-similar-note" role="alert">The word matches above are complete, but the model could not be asked. {found.problem}</p>}
      {found && !found.problem && hits.length === 0 && (
        <p className="search-similar-note">{status.indexed === 0 ? "Nothing is indexed yet." : "No other messages were found."}</p>
      )}
      {hits.map((hit, at) => row(hit, at, (
        <>
          <span className="search-who">{senderName(hit.sender, agents)}</span>
          <span className="search-body">
            <span className="search-snippet">{hit.snippet}</span>
            <span className="search-from">{hit.title}</span>
          </span>
          <small>{when(hit.ts)}</small>
        </>
      )))}
      {hits.length > 0 && <p className="search-similar-note">The closest messages, nearest first. Something is always closest, so some may be about another thing.</p>}
      {found && !found.problem && coverage && <p className="search-similar-note">{coverage}</p>}
    </section>
  );
}
