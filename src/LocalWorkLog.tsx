import { useCallback, useEffect, useId, useRef, useState } from "react";
import { api, type LocalWorkLogView } from "./api";
import { wrappedFocusIndex } from "./feature-request.mjs";
import {
  OUTCOMES, SHOWN_ROWS, correctionLabel, durationWords, filterTurns, modelsOf, outcomeLabel, percentWords, speedWords, stamp,
  summarize, summaryText, type LocalWorkTurn,
} from "./local-work-log.mjs";
import "./local-work-log.css";

/**
 * The switch for the local work log, shown with the other local-AI settings. The log is on
 * unless it is turned off here, so the text says where it is kept and that it goes nowhere.
 */
export function LocalWorkLogSwitch({ on, onSaved, onError }: {
  on: boolean;
  onSaved: (on: boolean) => void;
  onError: (message: string) => void;
}) {
  return (
    <>
      <label className="toggle">
        <input
          type="checkbox"
          checked={on}
          onChange={(event) => {
            const next = event.target.checked;
            api.setLocalWorkLog(next).then(() => onSaved(next)).catch((error) => onError(`Couldn't update setting: ${error}`));
          }}
        />
        Keep a work log for local AIs
      </label>
      <p className="muted small">
        On unless you turn it off. Each turn a local AI takes adds one line to <code>logs/local-work.jsonl</code> in Consilium's data
        folder: the model, the start of the request, how long it took, any thinking the model gave, and what Consilium sent back or
        held. Keys and tokens are masked, and no prompt is saved whole. The log stays on this computer: it is never sent to an AI,
        never synced to a linked computer, and not part of any export. To read it, open Local AIs below the Council and choose Show
        the work log.
      </p>
    </>
  );
}

/** What one opened row shows under it: the figures, the steps in order, and the thinking. */
function TurnDetail({ turn, detailed }: { turn: LocalWorkTurn; detailed: boolean }) {
  const size = [
    `${turn.request_chars.toLocaleString()} characters`,
    turn.prompt_tokens !== null ? `${turn.prompt_tokens.toLocaleString()} prompt tokens` : "prompt tokens not reported",
    turn.window_tokens !== null ? `window ${turn.window_tokens.toLocaleString()} tokens` : "window not reported",
    turn.request_cut ? "shortened to fit" : "",
  ].filter(Boolean).join(", ");
  const speed = speedWords(turn.tokens_per_second);
  const reply = [
    turn.reply_tokens !== null ? `${turn.reply_tokens.toLocaleString()} tokens` : "tokens not reported",
    speed && `${speed}${turn.speed_from === "wall_clock" ? " over the whole wait, which includes reading the prompt" : ", measured by the server"}`,
    turn.requests > 1 ? `asked ${turn.requests} times` : "",
    turn.retries ? `${turn.retries} sent again after a server error` : "",
  ].filter(Boolean).join(", ");
  return (
    <div className="local-work-detail">
      <dl>
        <dt>Asked</dt>
        <dd>{turn.asked || "Nothing was recorded."}</dd>
        <dt>Model</dt>
        <dd>{turn.model} as {turn.agent}, on {turn.computer}{turn.mode ? `, ${turn.mode} mode` : ""}</dd>
        <dt>Request</dt>
        <dd>{size}</dd>
        <dt>Reply</dt>
        <dd>{reply}</dd>
        <dt>Commands</dt>
        <dd>
          {turn.command_boxes === 0
            ? "No command boxes."
            : `${turn.command_boxes} written, ${turn.boxes_posted} left to run.`}
        </dd>
        {turn.replied && (
          <>
            <dt>Posted</dt>
            <dd className="local-work-pre">{turn.replied}</dd>
          </>
        )}
        {turn.handover && (
          <>
            <dt>Hand-over</dt>
            <dd>{turn.handover.to ? `To ${turn.handover.to}` : "No cloud AI to take it"}: {turn.handover.reason}</dd>
          </>
        )}
        {turn.error && (
          <>
            <dt>Error</dt>
            <dd>{turn.error}</dd>
          </>
        )}
        <dt>Conversation</dt>
        <dd><code>{turn.conversation}</code></dd>
      </dl>
      <strong className="small">Steps</strong>
      {turn.steps.length ? (
        <ol className="local-work-steps">
          {turn.steps.map((step, index) => <li key={index}>{step}</li>)}
        </ol>
      ) : (
        <p className="muted small">Nothing was sent back, held or handed over.</p>
      )}
      <strong className="small">Thinking</strong>
      {turn.thinking ? (
        <pre className="local-work-thinking">{turn.thinking}</pre>
      ) : (
        <p className="muted small">
          {turn.thinking_chars > 0 && !detailed
            ? `This turn's thinking (${turn.thinking_chars.toLocaleString()} characters) is in the log file; the window loads it for the newest turns only.`
            : "The model gave no thinking for this turn. A model on a linked computer sends back only its answer."}
        </p>
      )}
    </div>
  );
}

/**
 * The local work log: a line of figures for each model, then the newest turns, each of which
 * opens to its steps and thinking. It reads the log when it opens and when Refresh is pressed;
 * it never changes a line.
 */
export function LocalWorkLog({ onClose }: { onClose: () => void }) {
  const title = useId();
  const dialog = useRef<HTMLDivElement>(null);
  const [view, setView] = useState<LocalWorkLogView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [model, setModel] = useState("");
  const [outcome, setOutcome] = useState("");
  const [open, setOpen] = useState<string | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setView(await api.localWorkLog());
    } catch (cause) {
      setError(`Couldn't read the work log: ${cause}`);
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const turns = view?.entries ?? [];
  const models = modelsOf(turns);
  // A model that left the log (after Clear) must not keep filtering to nothing.
  const chosenModel = models.includes(model) ? model : "";
  const filtered = filterTurns(turns, { model: chosenModel, outcome });
  const shown = filtered.slice(0, SHOWN_ROWS);
  const summary = summarize(turns);

  async function copy() {
    setError("");
    try {
      await navigator.clipboard.writeText(summaryText(turns, { kept: view?.kept }));
      setNote("Summary copied.");
    } catch (cause) {
      setError(`Couldn't copy the summary: ${cause}`);
    }
  }

  async function openFolder() {
    setError("");
    try {
      await api.openLocalWorkLogFolder();
    } catch (cause) {
      setError(`Couldn't open the log's folder: ${cause}`);
    }
  }

  async function clear() {
    setConfirmClear(false);
    setError("");
    try {
      await api.clearLocalWorkLog();
      setOpen(null);
      setNote("The work log was cleared.");
      await load();
    } catch (cause) {
      setError(`Couldn't clear the work log: ${cause}`);
    }
  }

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialog}
        className="modal local-work-log"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-busy={loading}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onClose();
          }
          if (event.key !== "Tab") return;
          // Keep Tab inside the dialog, through the filters as well as the buttons.
          const stops = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("button, select"));
          const next = wrappedFocusIndex(stops.indexOf(document.activeElement as HTMLElement), stops.length, event.shiftKey);
          if (next >= 0) {
            event.preventDefault();
            stops[next].focus();
          }
        }}
      >
        <h2 id={title}>Local AI work log</h2>
        <p className="muted small">
          One line for each turn a local AI took, kept on this computer in <code>logs/local-work.jsonl</code> in Consilium's data folder.
          It is never sent to an AI, synced to a linked computer or put in an export.
          {view && !view.on && " The log is switched off in Settings, so no new turns are being added."}
        </p>
        {view && turns.length > 0 && (
          <>
            <div className="local-work-summary" role="table" aria-label="Summary for each model">
              <div className="local-work-summary-row local-work-summary-head" role="row">
                <span role="columnheader">Model</span>
                <span role="columnheader">Turns</span>
                <span role="columnheader" title="Answered with nothing sent back, held or handed over">Clean</span>
                <span role="columnheader" title="The middle speed of its turns">Typical speed</span>
                <span role="columnheader">Hand-overs</span>
                <span role="columnheader">Most frequent correction</span>
              </div>
              {summary.map((row) => (
                <div key={row.model} className="local-work-summary-row" role="row">
                  <span role="cell"><strong>{row.model}</strong>{row.computers.length > 0 && <small className="muted"> {row.computers.join(", ")}</small>}</span>
                  <span role="cell">{row.turns}</span>
                  <span role="cell">{percentWords(row.cleanShare)}</span>
                  <span role="cell">{speedWords(row.speed) || "Not reported"}</span>
                  <span role="cell">{row.handovers}</span>
                  <span role="cell">{row.topCorrection ? `${correctionLabel(row.topCorrection.key)} (${row.topCorrection.turns})` : "None"}</span>
                </div>
              ))}
            </div>
            <p className="muted small">
              Over {turns.length === view.kept ? `all ${view.kept}` : `the newest ${turns.length} of ${view.kept}`} turns kept. Clean means it answered
              with nothing sent back, held or handed over. Speed is the reply's tokens over the wait unless the model's server measures it.
            </p>
            <div className="row local-work-filters">
              <label className="small">
                Model{" "}
                <select value={chosenModel} onChange={(event) => setModel(event.target.value)}>
                  <option value="">All models</option>
                  {models.map((name) => <option key={name} value={name}>{name}</option>)}
                </select>
              </label>
              <label className="small">
                Ended{" "}
                <select value={outcome} onChange={(event) => setOutcome(event.target.value)}>
                  <option value="">Any way</option>
                  {OUTCOMES.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}
                </select>
              </label>
              <span className="muted small" role="status">
                {filtered.length > shown.length ? `Newest ${shown.length} of ${filtered.length} turns` : `${filtered.length} ${filtered.length === 1 ? "turn" : "turns"}`}
              </span>
            </div>
            {shown.length ? (
              <ol className="local-work-turns" role="list" aria-label="Turns, newest first">
                {shown.map((turn) => {
                  const isOpen = open === turn.id;
                  const marks = [
                    turn.corrections.length ? `${turn.corrections.length} corrected` : "",
                    turn.thinking_chars > 0 ? "thinking" : "",
                  ].filter(Boolean).join(", ");
                  return (
                    <li key={turn.id}>
                      <button
                        type="button"
                        className={`local-work-row outcome-${turn.outcome}`}
                        aria-expanded={isOpen}
                        onClick={() => setOpen(isOpen ? null : turn.id)}
                      >
                        <span className="local-work-when">{stamp(turn.ts).slice(5)}</span>
                        <span className="local-work-model">{turn.model}</span>
                        <span className="local-work-asked">{turn.asked || "(nothing recorded)"}</span>
                        <span className="local-work-took">{durationWords(turn.duration_ms)}</span>
                        <span className="local-work-speed">{speedWords(turn.tokens_per_second)}</span>
                        <span className="local-work-ended">{outcomeLabel(turn.outcome)}{marks && <small className="muted"> {marks}</small>}</span>
                      </button>
                      {isOpen && <TurnDetail turn={turn} detailed={turns.indexOf(turn) < view.detailed} />}
                    </li>
                  );
                })}
              </ol>
            ) : (
              <p className="muted small">No turn matches these filters.</p>
            )}
          </>
        )}
        {view && turns.length === 0 && !loading && (
          <p className="small" role="status">
            No turns are logged yet. {view.on ? "The next answer from a local AI will appear here." : "Turn the work log on in Settings to start one."}
          </p>
        )}
        {loading && !view && <p className="muted small" role="status">Reading the work log…</p>}
        {error && <p className="error small" role="alert">{error}</p>}
        {note && !error && <p className="muted small" role="status">{note}</p>}
        {confirmClear ? (
          <div className="row end" role="alertdialog" aria-label="Clear the work log">
            <span className="small">Delete every logged turn from this computer? This cannot be undone.</span>
            <button type="button" autoFocus className="btn small-btn" onClick={() => setConfirmClear(false)}>Keep the log</button>
            <button type="button" className="btn small-btn danger" onClick={() => void clear()}>Clear the log</button>
          </div>
        ) : (
          <div className="row end">
            <button type="button" className="btn ghost small-btn" aria-disabled={loading} onClick={() => { if (!loading) void load(); }}>
              {loading ? "Reading…" : "Refresh"}
            </button>
            <button type="button" className="btn ghost small-btn" aria-disabled={!turns.length} onClick={() => { if (turns.length) void copy(); }}>
              Copy summary
            </button>
            <button type="button" className="btn ghost small-btn" onClick={() => void openFolder()}>Open the log's folder</button>
            <button type="button" className="btn ghost small-btn" aria-disabled={!view?.kept} onClick={() => { if (view?.kept) setConfirmClear(true); }}>
              Clear the log
            </button>
            <button type="button" autoFocus className="btn primary" onClick={onClose}>Done</button>
          </div>
        )}
      </div>
    </div>
  );
}
