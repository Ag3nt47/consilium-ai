import { useEffect, useId, useMemo, useRef, useState } from "react";
import { api, type AgentInfo } from "./api";
import { useCapability } from "./features/capabilities";
import { wrappedFocusIndex } from "./feature-request.mjs";
import {
  FAIRNESS, MIN_SAMPLES, MIN_TAIL_SAMPLES, TASK_KINDS, TOO_FEW, WINDOWS, commandsCell, localCell, scoreRows, suggestion, summaryText, tasksCell,
  timeCell, tokensCell, turnsCell, windowStart, type ScoreCell, type ScorecardReport, type ScorecardWindowId,
} from "./scorecard-figures.mjs";
import "./scorecard-panel.css";

type Scope = "project" | "all";

/** One figure with what it rests on under it, so no number stands without its count. */
function Cell({ cell }: { cell: ScoreCell }) {
  return (
    <span role="cell" className={cell.main === TOO_FEW ? "scorecard-few" : undefined}>
      {cell.main}
      {cell.note && <small>{cell.note}</small>}
    </span>
  );
}

/**
 * The scorecard: what each AI of this council did on this computer over the chosen days, counted
 * from records Consilium already keeps, and what those counts support saying about who has
 * finished the tasks it took. Its optional tie-break affects only automatic completion checks.
 */
export function Scorecard({ conversation, members, agents, selected = [], onClose }: {
  conversation: string | null;
  members: readonly AgentInfo[];
  agents: readonly AgentInfo[];
  selected?: readonly string[];
  onClose: () => void;
}) {
  const title = useId();
  const audit = useCapability("measured_completion");
  const dialog = useRef<HTMLDivElement>(null);
  const [window, setWindow] = useState<ScorecardWindowId>("7d");
  const [taskKind, setTaskKind] = useState("all");
  const [scope, setScope] = useState<Scope>("project");
  const [revision, setRevision] = useState(0);
  const request = useMemo(() => ({ conversation, window, revision }), [conversation, window, revision]);
  const [result, setResult] = useState<{ request: typeof request; report: ScorecardReport | null; error?: string }>();
  // Hide the previous figures during the very render that changes the labels, before the effect runs.
  const current = result?.request === request ? result : null;
  const report = current?.report ?? null;
  const loading = !current;
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);

  // A delayed timing change should refresh whichever conversation and window are open now.
  function refresh() {
    setRevision((n) => n + 1);
  }

  useEffect(() => {
    let active = true;
    setError("");
    async function readReport() {
      try {
        const next = await api.scorecard(request.conversation, windowStart(request.window));
        if (active) setResult({ request, report: next });
      } catch (cause) {
        if (active) setResult({ request, report: null, error: `Couldn't build the scorecard: ${cause}` });
      }
    }
    void readReport();
    return () => { active = false; };
  }, [request]);

  const names = Object.fromEntries(agents.map((agent) => [agent.id, agent.name]));
  // A historical decision may name an AI that has since left this council.
  const memberIds = [...new Set([...members.map((agent) => agent.id), ...selected])];
  const project = report?.project ?? null;
  // Like with like: the open conversation's project when it has one, unless everything is asked for.
  const shownScope: Scope = project && scope === "project" ? "project" : "all";
  const { rows, others } = scoreRows(report ? (shownScope === "project" ? report.here : report.overall) : [], memberIds, taskKind);
  const said = suggestion(rows, { names, project: shownScope === "project" ? project : null, window });
  const read = report?.read;

  async function copy() {
    setError("");
    try {
      await navigator.clipboard.writeText(summaryText(report, { memberIds, names, scope: shownScope, window, taskKind }));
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
      setError(`Couldn't open the logs' folder: ${cause}`);
    }
  }

  async function setTiming(on: boolean) {
    setError("");
    try {
      await api.setCloudTurnLog(on);
      setNote(on ? "Cloud AIs' turns are timed again from now on." : "Cloud AIs' turns are no longer timed. The lines already kept stay until you clear them.");
      refresh();
    } catch (cause) {
      setError(`Couldn't update setting: ${cause}`);
    }
  }

  async function clear() {
    setConfirmClear(false);
    setError("");
    try {
      await api.clearCloudTurnLog();
      setNote("The timing log was cleared.");
      refresh();
    } catch (cause) {
      setError(`Couldn't clear the timing log: ${cause}`);
    }
  }

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        ref={dialog}
        className="modal scorecard"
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
          // Keep Tab inside the dialog, through the pickers and the switch as well as the buttons.
          const stops = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("button, select, input, summary"));
          const next = wrappedFocusIndex(stops.indexOf(document.activeElement as HTMLElement), stops.length, event.shiftKey);
          if (next >= 0) {
            event.preventDefault();
            stops[next].focus();
          }
        }}
      >
        <h2 id={title}>Scorecard</h2>
        {selected.length > 0 && <p className="small">Comparing the current council with the AI{selected.length === 1 ? "" : "s"} selected for that decision
          {" "}<strong>{selected.map((id) => names[id] ?? id).join(", ")}</strong>. The table uses your current filters. The decision log shows which rule applied at the time.</p>}
        <p className="muted small">
          What each AI in this council did on this computer, counted from records Consilium already keeps. Each figure says what it
          counts and how many it rests on; a share or a typical time that rests on fewer than {MIN_SAMPLES} reads "{TOO_FEW}".
        </p>
        <div className="row scorecard-filters">
          <label className="small">
            Window{" "}
            <select value={window} onChange={(event) => setWindow(event.target.value as ScorecardWindowId)}>
              {WINDOWS.map((choice) => <option key={choice.id} value={choice.id}>{choice.label}</option>)}
            </select>
          </label>
          {project && (
            <label className="small">
              Counted from{" "}
              <select value={shownScope} onChange={(event) => setScope(event.target.value as Scope)}>
                <option value="project">This project ({project})</option>
                <option value="all">Every conversation</option>
              </select>
            </label>
          )}
          <label className="small">
            Task kind{" "}
            <select value={taskKind} onChange={(event) => setTaskKind(event.target.value)}>
              {Object.entries(TASK_KINDS).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
            </select>
          </label>
          {report && !project && <span className="muted small">This conversation has no project folder, so every conversation is counted.</span>}
        </div>
        {taskKind !== "all" && <p className="muted small">
          Only task counts and completion comparisons are filtered. Kind is estimated from current board titles.
          Unmatched titles count as Other. Unavailable means the task could not be matched to the current board.
        </p>}
        {report && (
          <div className="scorecard-table" role="table" aria-label="Figures for each AI in this council">
            <div className="scorecard-row scorecard-head" role="row">
              <span role="columnheader">AI</span>
              <span role="columnheader">Turns</span>
              <span role="columnheader">Time to answer</span>
              <span role="columnheader">Tokens</span>
              <span role="columnheader">Tasks it took</span>
              <span role="columnheader">Command boxes</span>
            </div>
            {rows.map((row) => {
              const local = localCell(row);
              return (
                <div key={row.agent} className={`scorecard-row${row.empty ? " scorecard-empty" : ""}`} role="row">
                  <span role="rowheader">
                    {names[row.agent] ?? row.agent}
                    {selected.includes(row.agent) && <small>Selected for this decision</small>}
                    {row.models.length > 0 && <small>{row.models.join(", ")}</small>}
                  </span>
                  {row.empty ? (
                    <span role="cell" className="scorecard-nothing">{taskKind === "all" ? "Nothing recorded in this window." : "Nothing recorded for this selection."}</span>
                  ) : (
                    <>
                      <Cell cell={turnsCell(row)} />
                      <Cell cell={timeCell(row)} />
                      <Cell cell={tokensCell(row)} />
                      <Cell cell={tasksCell(row)} />
                      <Cell cell={commandsCell(row)} />
                      {local.main && (
                        <span role="cell" className="scorecard-local">
                          Local work log: {local.main}; {local.note}
                        </span>
                      )}
                    </>
                  )}
                </div>
              );
            })}
            {rows.length === 0 && <p className="muted small">This council has no AI in it.</p>}
          </div>
        )}
        {report && others.length > 0 && (
          <p className="muted small">
            Not in this council, with records in this window: {others.map((id) => names[id] ?? id).join(", ")}.
          </p>
        )}
        {report && (
          <div className="scorecard-suggestion" role="note" aria-label="What the figures support">
            <strong>What the figures support</strong>
            {said.lines.map((line) => <p key={line}>{line}</p>)}
            <p className="muted small">
              {FAIRNESS} Task kinds are estimates. No AI receives these figures.
            </p>
          </div>
        )}
        {audit.known && (
          <>
            <label className="toggle">
              <input type="checkbox" checked={audit.on} disabled={audit.saving} onChange={(event) => void audit.set(event.target.checked)} />
              Use the scorecard for tied completion checks
            </label>
            <p className="muted small">
              Only when the task board reaches 100%. Among eligible AIs tied on provider priority and remaining allowance,
              each must have at least {MIN_SAMPLES} tasks in this project over the past 30 days. One AI’s 90% range for
              tasks finished must be above all the others. Otherwise council order wins. This rule counts all task kinds regardless of the filters above.
            </p>
            {audit.on && report?.audit && (
              <p className="small">
                Latest check with this setting in this conversation ({new Date(report.audit.at).toLocaleString()}).
                {" "}<strong>{names[report.audit.agent] ?? report.audit.agent}</strong> was selected. {report.audit.reason}
              </p>
            )}
            {audit.error && <p className="kit-error" role="alert">{audit.error}</p>}
          </>
        )}
        <details className="scorecard-columns small">
          <summary>What each column counts</summary>
          <dl>
            <dt>Turns</dt>
            <dd>Answers posted in a conversation, and turns that ended with "couldn't answer". Passes and stopped turns are in neither.</dd>
            <dt>Time to answer</dt>
            <dd>
              From the request going out to the AI's reply, for turns it replied to: the middle one ("typical", from {MIN_SAMPLES}
              timed turns) and the time one turn in ten went beyond (from {MIN_TAIL_SAMPLES}). For an AI that works with its own
              tools this includes that work. Cloud AIs are timed by the timing log below, local AIs by their work log.
            </dd>
            <dt>Tokens</dt>
            <dd>Tokens in and out as the AI's own tool reported them, on the turns that reported any. No cost is shown: Consilium holds no price for any AI, and none is invented.</dd>
            <dt>Tasks it took</dt>
            <dd>
              Tasks on the task board the AI took or was handed in this window, and where each stood at the end of it: finished,
              handed on to another, blocked, or still open. Finished means marked done on the board, by the AI itself or by you:
              nobody need have checked the work. "Reopened after done" counts tasks marked done and then opened again. A share is
              given from {MIN_SAMPLES} tasks.
            </dd>
            <dt>Command boxes</dt>
            <dd>Command boxes and tool calls of the AI that were run, how many ended in an error, and how many were denied instead of run.</dd>
            <dt>Local work log</dt>
            <dd>For a local AI: its typical speed, the turns Consilium had to correct, its hand-overs to a cloud AI and its failed checks.</dd>
          </dl>
        </details>
        <label className="toggle">
          <input type="checkbox" checked={report?.cloud_turn_log ?? true} disabled={!report} onChange={(event) => void setTiming(event.target.checked)} />
          Time cloud AIs' turns for the scorecard
        </label>
        <p className="muted small">
          On unless you turn it off. Each turn a cloud AI finishes adds one line to <code>logs/cloud-turns.jsonl</code> in Consilium's
          data folder: when, in which conversation, which AI and model, how long it took and how it ended. No request and no reply is
          saved. The log stays on this computer: it is never sent to an AI, never synced to a linked computer, and not part of any
          export. Everything else here is counted from the conversations and the local work log, which are kept in the same data
          folder.
          {report && !report.local_work_log && " The local work log is switched off in Settings, so local AIs are not being timed."}
        </p>
        {read && (
          <p className="muted small" role="status">
            Built in {read.took_ms.toLocaleString()} ms from {read.conversations.toLocaleString()} conversation{read.conversations === 1 ? "" : "s"} with
            activity in the window, {read.cloud_turns.toLocaleString()} timed cloud turn{read.cloud_turns === 1 ? "" : "s"} and{" "}
            {read.local_turns.toLocaleString()} logged local turn{read.local_turns === 1 ? "" : "s"}.
            {read.conversations_left_out > 0 && ` The ${read.conversations_left_out.toLocaleString()} least recently used conversations were left out.`}
            {read.logs_shortened > 0 && ` Only the newest part of ${read.logs_shortened.toLocaleString()} very long conversation${read.logs_shortened === 1 ? "" : "s"} was read.`}
          </p>
        )}
        {current?.error && <p className="error small" role="alert">{current.error}</p>}
        {error && <p className="error small" role="alert">{error}</p>}
        {note && !error && !current?.error && <p className="muted small" role="status">{note}</p>}
        {confirmClear ? (
          <div className="row end" role="alertdialog" aria-label="Clear the timing log">
            <span className="small">Delete every timed cloud turn from this computer? This cannot be undone.</span>
            <button type="button" autoFocus className="btn small-btn" onClick={() => setConfirmClear(false)}>Keep the log</button>
            <button type="button" className="btn small-btn danger" onClick={() => void clear()}>Clear the timing log</button>
          </div>
        ) : (
          <div className="row end">
            <button type="button" className="btn ghost small-btn" aria-disabled={loading} onClick={() => { if (!loading) refresh(); }}>
              {loading ? "Reading…" : "Refresh"}
            </button>
            <button type="button" className="btn ghost small-btn" aria-disabled={!report} onClick={() => { if (report) void copy(); }}>
              Copy summary
            </button>
            <button type="button" className="btn ghost small-btn" onClick={() => void openFolder()}>Open the logs' folder</button>
            <button type="button" className="btn ghost small-btn" onClick={() => setConfirmClear(true)}>Clear the timing log</button>
            <button type="button" autoFocus className="btn primary" onClick={onClose}>Done</button>
          </div>
        )}
      </div>
    </div>
  );
}
