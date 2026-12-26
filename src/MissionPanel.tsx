import { useCallback, useEffect, useRef, useState } from "react";
import { api, onEvent, senderName, type AgentInfo } from "./api";
import {
  conditionsOf, missionStatus, proofText, tookText, undoneText, undoQuestion, type Mission, type MissionReport,
} from "./mission.mjs";
import { ProjectTemplates } from "./ProjectTemplates";
import "./mission.css";

/** The open conversation's missions, read again when Consilium or the person writes there. */
export function useMissions(conversation: string | null): { missions: Mission[]; failed: string; refresh: () => Promise<void> } {
  const [found, setFound] = useState<{ conversation: string | null; missions: Mission[]; failed: string }>({ conversation: null, missions: [], failed: "" });
  const newest = useRef(0);
  const refresh = useCallback(async () => {
    const mine = ++newest.current;
    if (!conversation) return;
    const next = await api.missions(conversation).then((missions) => ({ missions, failed: "" }), (error) => ({ missions: [], failed: String(error) }));
    if (mine === newest.current) setFound({ conversation, ...next });
  }, [conversation]);
  useEffect(() => {
    void refresh();
    const stop = onEvent((event) => {
      if (event.conversation === conversation && (event.sender === "human" || event.kind === "system")) void refresh();
    });
    return () => { newest.current += 1; void stop.then((unlisten) => unlisten()); };
  }, [conversation, refresh]);
  // Never the last conversation's missions while this one's are read.
  return found.conversation === conversation ? { missions: found.missions, failed: found.failed, refresh } : { missions: [], failed: "", refresh };
}

function Report({ report, agents }: { report: MissionReport; agents: AgentInfo[] }) {
  return (
    <div className="mission-report">
      {report.gaps.length > 0 && (
        <div className="mission-gaps"><strong>Still missing</strong><ul>{report.gaps.map((gap) => <li key={gap}>{gap}</li>)}</ul></div>
      )}
      <ol className="mission-conditions">
        {report.conditions.map((condition, index) => {
          const proof = proofText(condition.proof);
          return <li key={index}><span className={`mission-mark ${proof.tone}`} aria-hidden="true">{proof.mark}</span><div>{condition.text}<small>{proof.text}</small></div></li>;
        })}
      </ol>
      <dl>
        <dt>Checks</dt><dd>{report.checks}</dd>
        <dt>Commands here</dt><dd>{report.commands} run, {report.commands_failed} failed</dd>
        <dt>Took</dt><dd>{tookText(report.took_ms)}, {report.tokens.toLocaleString()} tokens</dd>
        {report.by && <><dt>Reported by</dt><dd>{senderName(report.by, agents)}</dd></>}
      </dl>
      {report.files > 0 && (
        <details>
          <summary>{report.files} {report.files === 1 ? "file" : "files"} changed (+{report.added} −{report.removed} lines)</summary>
          <ul className="mission-files">
            {report.changes.map((change) => (
              <li key={change.path}><code>{change.path}</code> <small>{change.how}{change.added !== null && ` +${change.added} −${change.removed ?? 0}`}</small></li>
            ))}
            {report.changes.length < report.files && <li>and {report.files - report.changes.length} more</li>}
          </ul>
          {report.commits?.length ? <ul className="mission-files">{report.commits.map((commit) => <li key={commit}><code>{commit}</code></li>)}</ul> : null}
        </details>
      )}
    </div>
  );
}

export function MissionPanel({ conversation, missions, failed, agents, targets, workspace, autoRun, busy, waiting, onRefresh, onWaiting, onNight, onClose }: {
  conversation: string;
  missions: Mission[];
  failed: string;
  agents: AgentInfo[];
  targets: string[];
  workspace: string | null;
  autoRun: boolean;
  busy: boolean;
  /** How much waits for the person in this conversation. */
  waiting: number;
  onRefresh: () => Promise<void>;
  onWaiting: () => void;
  onNight: () => void;
  onClose: () => void;
}) {
  const [goal, setGoal] = useState("");
  const [conditions, setConditions] = useState("");
  const [asking, setAsking] = useState<"stop" | string | null>(null);
  const [working, setWorking] = useState("");
  const [error, setError] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const running = missions.find((mission) => mission.state === "working");
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    panel.current?.querySelector<HTMLElement>("textarea, button")?.focus();
    return () => before?.focus?.();
  }, []);

  // A pressed button that goes away leaves the focus nowhere, and Escape with it.
  useEffect(() => {
    if (document.activeElement === document.body) panel.current?.focus();
  });

  async function act(name: string, work: () => Promise<unknown>) {
    if (working) return;
    setWorking(name);
    setError("");
    try {
      await work();
      setAsking(null);
    } catch (failure) {
      setError(String(failure));
    } finally {
      await onRefresh();
      setWorking("");
    }
  }

  const start = () => act("start", async () => {
    await api.startMission(conversation, goal, conditionsOf(conditions), targets);
    setGoal("");
    setConditions("");
  });

  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="modal mission-panel" role="dialog" aria-modal="true" aria-label="Mission" tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
        <div className="approval-inbox-head"><h2>Mission</h2><button type="button" className="btn small-btn" onClick={onClose}>Close</button></div>
        <div className="mission-scroll">
          {(error || failed) && <p className="error-text" role="alert">{error || failed}</p>}
          <button type="button" className="btn small-btn mission-night" onClick={onNight}>Night shift: a list of jobs while you are away…</button>
          {!running && (
            <form onSubmit={(event) => { event.preventDefault(); void start(); }}>
              <p className="muted small">Give the council one job and leave it. It plans the work, shares it out, and comes back with one report that says what is proved and what is not.</p>
              <ProjectTemplates folder={Boolean(workspace)} onFill={(goal, done) => { setGoal(goal); setConditions(done); }} />
              <label>What should be done?
                <textarea rows={3} value={goal} maxLength={4000} onChange={(event) => setGoal(event.target.value)} placeholder="Build a landing page for the bakery and get it ready to publish" />
              </label>
              <label>Done when (one a line)
                <textarea rows={4} value={conditions} onChange={(event) => setConditions(event.target.value)} placeholder={"The page is at site/index.html\nnpm test passes\nIt works on a phone"} />
              </label>
              <ul className="muted small mission-notes">
                <li>{workspace ? "Your files are saved first, so you can put them all back afterwards if this is a Git project." : "This conversation has no project folder, so there will be nothing to undo and no checks to run."}</li>
                <li>{autoRun ? "Auto-run is on: commands run by themselves, and Consilium runs the project's checks before it accepts “done”." : "Auto-run is off: each command waits for your click, so it will pause while you are away. You can turn it on beside the message box."}</li>
              </ul>
              <button type="submit" className="btn primary" disabled={!goal.trim() || !!working || busy}>{working === "start" ? "Starting…" : "Start mission"}</button>
              {busy && <small className="muted"> The AIs are still answering here.</small>}
            </form>
          )}
          {missions.map((mission) => {
            const status = missionStatus(mission, { busy, waiting });
            return (
              <section key={mission.id} className="mission-card" aria-label={mission.goal}>
                <div className="mission-card-head"><span className={`mission-state ${status.tone}`}>{status.text}</span><small>{new Date(mission.started).toLocaleString()}</small></div>
                <p className="mission-goal">{mission.goal}</p>
                {mission.report ? <Report report={mission.report} agents={agents} /> : <ol className="mission-conditions plain">{mission.done_when.map((text, index) => <li key={index}>{text}</li>)}</ol>}
                {mission.state === "working" && mission.tries > 0 && <p className="muted small">Sent back {mission.tries} {mission.tries === 1 ? "time" : "times"} because something was missing.</p>}
                {mission.no_undo && <p className="muted small">No undo: {mission.no_undo}.</p>}
                {mission.undone && <p className="muted small">{undoneText(mission.undone)}</p>}
                {asking === mission.id && mission.report ? (
                  <div className="mission-ask"><p>{undoQuestion(mission.report)}</p>
                    <button type="button" className="btn small-btn deny" disabled={!!working} onClick={() => void act("undo", () => api.undoMission(conversation, mission.id))}>{working === "undo" ? "Putting files back…" : "Undo the mission"}</button>
                    <button type="button" className="btn small-btn" disabled={!!working} onClick={() => setAsking(null)}>Keep it</button>
                  </div>
                ) : asking === "stop" && mission.state === "working" ? (
                  <div className="mission-ask"><p>Stop the AIs and end this mission? Its files stay as they are now, and you can undo them afterwards.</p>
                    <button type="button" className="btn small-btn deny" disabled={!!working} onClick={() => void act("stop", () => api.stopMission(conversation))}>{working === "stop" ? "Stopping…" : "Stop the mission"}</button>
                    <button type="button" className="btn small-btn" disabled={!!working} onClick={() => setAsking(null)}>Keep going</button>
                  </div>
                ) : (
                  <div className="mission-ask">
                    {mission.state === "working" && waiting > 0 && <button type="button" className="btn small-btn approve" onClick={onWaiting}>See what is waiting</button>}
                    {mission.state === "working" && <button type="button" className="btn small-btn" onClick={() => setAsking("stop")}>Stop…</button>}
                    {mission.can_undo && <button type="button" className="btn small-btn" onClick={() => setAsking(mission.id)}>Undo…</button>}
                  </div>
                )}
              </section>
            );
          })}
        </div>
      </div>
    </div>
  );
}
