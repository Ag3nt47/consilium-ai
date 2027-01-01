import { useCallback, useEffect, useRef, useState } from "react";
import { api, senderName, type AgentInfo } from "./api";
import { conditionsOf } from "./mission.mjs";
import {
  clockNow, folderText, hasChanges, jobActions, jobProof, jobStatus, minutesOf, overlapText, progress, removeQuestion, shiftText, timeText,
  type NightItem, type NightJob, type NightSettings, type NightShift,
} from "./night-shift.mjs";
import { DiffReview } from "./ApprovalReview";
import { jobIsCurrent } from "./approval-review.mjs";
import "./mission.css";

const ACTIONS = { merge: "Review & merge", retry: "Try again", remove: "Remove" } as const;

function SettingsForm({ saved, working, onSave }: { saved: NightSettings; working: boolean; onSave: (settings: NightSettings) => void }) {
  const [form, setForm] = useState(saved);
  const set = (change: Partial<NightSettings>) => setForm((now) => ({ ...now, ...change }));
  const time = (name: "from" | "until") => (
    <input type="time" value={timeText(form[name])} disabled={!form.on} aria-label={name === "from" ? "Starts at" : "Ends at"}
      onChange={(event) => { const minutes = minutesOf(event.target.value); if (minutes !== null) set({ [name]: minutes }); }} />
  );
  const number = (name: "jobs" | "minutes", label: string, least: number, most: number) => (
    <label>{label}<input type="number" min={least} max={most} value={form[name]} onChange={(event) => set({ [name]: Number(event.target.value) })} /></label>
  );
  return (
    <form className="night-settings" onSubmit={(event) => { event.preventDefault(); onSave(form); }}>
      <label className="night-check"><input type="checkbox" checked={form.commands} onChange={(event) => set({ commands: event.target.checked, ...(event.target.checked ? {} : { on: false }) })} />
        <span>Let commands run by themselves in the night shift's copies of the project
          <small>Needed for any job. Installing, publishing, administrator and possibly destructive command boxes still wait for you. An AI with Full capacity can also run its own tools without a box, as it can now.</small></span></label>
      <label className="night-check"><input type="checkbox" checked={form.on} disabled={!form.commands} onChange={(event) => set({ on: event.target.checked })} />
        <span>Start by itself every night, from {time("from")} until {time("until")}</span></label>
      <label className="night-check"><input type="checkbox" checked={form.from_list} onChange={(event) => set({ from_list: event.target.checked })} />
        <span>When my jobs are done, take the next open entry of the project's own to-do list</span></label>
      <label className="night-check"><input type="checkbox" checked={form.look} onChange={(event) => set({ look: event.target.checked })} />
        <span>Then look for one improvement that can be measured, and make it</span></label>
      <label>Jobs at the same time
        <select value={form.abreast} onChange={(event) => set({ abreast: Number(event.target.value) })}>
          <option value={1}>One</option>
          <option value={2}>Two</option>
          <option value={3}>Three</option>
        </select>
        <small>Two or three get through a list sooner and use your allowance as much faster. Each job is told which files the others have changed. A council of only local AIs does one at a time.</small></label>
      <label>Finished work
        <select value={form.finish} onChange={(event) => set({ finish: event.target.value as NightSettings["finish"] })}>
          <option value="keep">Keep it on a branch for me to merge</option>
          <option value="merge">Merge it if checks and review passed and the project has not changed since</option>
        </select></label>
      <div className="night-limits">
        {number("jobs", "Jobs a night", 1, 50)}
        {number("minutes", "Minutes for one job", 10, 720)}
        <label>Tokens a night
          <select value={form.tokens} onChange={(event) => set({ tokens: Number(event.target.value) })}>
            {[...new Set([500_000, 1_000_000, 2_000_000, 5_000_000, 10_000_000, form.tokens])].sort((a, b) => a - b).map((tokens) => <option key={tokens} value={tokens}>{tokens.toLocaleString()}</option>)}
          </select></label>
      </div>
      <p className="muted small">A turn that is already running is finished first, so a limit can be passed by one turn. An AI that does not report its tokens is not counted.</p>
      <button type="submit" className="btn primary" disabled={working}>Save</button>
    </form>
  );
}

function Job({ job, overlaps, agents, working, onAct, onOpen, onReview }: {
  onReview: (job: NightJob) => void;
  job: NightJob; overlaps: { title: string; files: string[] }[]; agents: AgentInfo[]; working: string; onAct: (job: NightJob, action: keyof typeof ACTIONS) => void; onOpen: (conversation: string) => void;
}) {
  const [asking, setAsking] = useState(false);
  const status = jobStatus(job);
  const proof = jobProof(job, (id) => senderName(id, agents));
  return (
    <li className="mission-card">
      <div className="mission-card-head"><span className={`mission-state ${status.tone}`}>{status.text}</span>
        <small>{job.source === "list" ? `from ${job.list_file}` : job.source === "look" ? "the council's own idea" : "your job"}</small></div>
      <p className="mission-goal">{job.title}</p>
      {proof && <p className="muted small">{proof}</p>}
      {job.review?.said && job.state !== "waiting" && <p className="muted small">The review said: {job.review.said}</p>}
      {job.why && <p className="small">{job.why}</p>}
      {overlaps.map((other) => <p key={other.title} className="small">{overlapText(other)}</p>)}
      {asking ? (
        <div className="mission-ask"><p>{removeQuestion(job)}</p>
          <button type="button" className="btn small-btn deny" disabled={!!working} onClick={() => { setAsking(false); onAct(job, "remove"); }}>Remove</button>
          <button type="button" className="btn small-btn" onClick={() => setAsking(false)}>Keep it</button>
        </div>
      ) : (
        <div className="mission-ask">
          {job.conversation && <button type="button" className="btn small-btn" onClick={() => onOpen(job.conversation!)}>Open its chat</button>}
          {hasChanges(job) && job.state !== "ready" && <button type="button" className="btn small-btn" onClick={() => onReview(job)}>See the changes</button>}
          {jobActions(job).map((action) => (
            <button key={action} type="button" className={`btn small-btn${action === "merge" ? " approve" : ""}`} disabled={!!working}
              onClick={() => {
                if (action === "merge") onReview(job);
                else if (action === "remove" && removeQuestion(job)) setAsking(true);
                else onAct(job, action);
              }}>
              {working === `${action} ${job.id}` ? "…" : ACTIONS[action]}
            </button>
          ))}
        </div>
      )}
    </li>
  );
}

export function NightShiftPanel({ conversation, workspace, view, failed, agents, onRefresh, onOpen, onClose }: {
  conversation: string | null;
  workspace: string | null;
  view: NightShift | null;
  failed: string;
  agents: AgentInfo[];
  onRefresh: () => Promise<void>;
  onOpen: (conversation: string) => void;
  onClose: () => void;
}) {
  const [review, setReview] = useState<NightJob | null>(null);
  const [items, setItems] = useState<NightItem[]>([]);
  const [title, setTitle] = useState("");
  const [conditions, setConditions] = useState("");
  const [working, setWorking] = useState("");
  const [error, setError] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    return () => before?.focus?.();
  }, []);
  const readList = useCallback(async () => {
    // A chat without a Git project has no list; adding a job there says why.
    setItems(conversation && workspace ? await api.nightItems(conversation).catch(() => []) : []);
  }, [conversation, workspace]);
  useEffect(() => { void readList(); }, [readList]);

  async function act(name: string, work: () => Promise<unknown>) {
    if (working) return;
    setWorking(name);
    setError("");
    try {
      await work();
    } catch (failure) {
      setError(String(failure));
    } finally {
      await onRefresh();
      await readList();
      setWorking("");
    }
  }

  const ready = view?.settings.commands ?? false;
  const better = view ? progress(view.jobs) : null;
  const elsewhere = view?.project && workspace && view.project !== workspace;
  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="modal mission-panel night-panel" role="dialog" aria-modal="true" aria-label="Night shift" tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
        <div className="approval-inbox-head"><h2>Night shift</h2><button type="button" className="btn small-btn" onClick={onClose}>Close</button></div>
        <div className="mission-scroll">
          {(error || failed) && <p className="error-text" role="alert">{error || failed}</p>}
          <p className="muted small">The council works through a list of jobs while you are away, each in its own copy of the project. Each job goes through the project's checks and a second AI's review; a job that had no second AI says so. Nothing is pushed or published.</p>
          {!view ? !failed && <p className="muted">Reading…</p> : <>
            <section className="night-now" aria-label="Now">
              <p role="status">{shiftText(view)}</p>
              {view.project && <p className="muted small">Project: <code>{folderText(view.project)}</code></p>}
              {better && <p className="muted small">Passed at the first try: {better.now}% of the last {better.jobs} jobs{better.before !== null && `, ${better.before}% of those before`}.</p>}
              {view.running
                ? <button type="button" className="btn small-btn deny" disabled={!!working} onClick={() => void act("stop", () => api.nightRun(false))}>Stop the night shift</button>
                : <button type="button" className="btn small-btn approve" disabled={!!working || !ready} title={ready ? undefined : "Allow commands in the settings below first"}
                    onClick={() => void act("start", () => api.nightRun(true))}>Start now</button>}
            </section>
            {conversation && !view.running && (
              <details open={!ready}>
                <summary>Settings</summary>
                {elsewhere && <p className="small">Saving moves the night shift to this chat's project: <code>{folderText(workspace)}</code></p>}
                <SettingsForm key={JSON.stringify(view.settings)} saved={view.settings} working={!!working}
                  onSave={(settings) => void act("save", () => api.nightSettings(conversation, settings, clockNow()))} />
              </details>
            )}
            {conversation && (
              <form onSubmit={(event) => { event.preventDefault(); void act("add", async () => {
                // The first line is the job; anything after it is detail.
                const [first, ...rest] = title.trim().split("\n");
                await api.nightAdd(conversation, first, rest.join("\n"), conditionsOf(conditions), null);
                setTitle(""); setConditions("");
              }); }}>
                <label>Add a job
                  <textarea rows={2} value={title} maxLength={1200} onChange={(event) => setTitle(event.target.value)} placeholder="Make the search ignore accents" /></label>
                <label>Done when (one a line, optional)
                  <textarea rows={2} value={conditions} onChange={(event) => setConditions(event.target.value)} placeholder="Searching “cafe” finds “café”" /></label>
                <button type="submit" className="btn" disabled={!title.trim() || !!working}>Add</button>
              </form>
            )}
            {conversation && items.length > 0 && (
              <details>
                <summary>From the project's own to-do list ({items.length})</summary>
                <ul className="night-items">
                  {items.map((item) => (
                    <li key={item.key}>
                      <div>{item.title}<small>{item.file}{item.not_alone && `; not taken by itself: ${item.not_alone}`}</small></div>
                      <button type="button" className="btn small-btn" disabled={!!working} aria-label={`Add ${item.title}`}
                        onClick={() => void act("add", () => api.nightAdd(conversation, item.title, "", [], item.key))}>Add</button>
                    </li>
                  ))}
                </ul>
              </details>
            )}
            <section aria-label="Jobs">
              <h3>Jobs</h3>
              {view.jobs.length === 0 ? <p className="muted small">None yet.</p> : (
                <ul className="night-jobs">
                  {[...view.jobs].sort((a, b) => rank(a) - rank(b) || a.added - b.added).map((job) => (
                    <Job key={job.id} job={job} onReview={setReview} overlaps={view.overlaps[job.id] ?? []} agents={agents} working={working} onOpen={onOpen}
                      onAct={(job, action) => void act(`${action} ${job.id}`, () => api.nightJob(job.id, action))} />
                  ))}
                </ul>
              )}
            </section>
            {view.lessons.length > 0 && (
              <details>
                <summary>What it has learned ({view.lessons.length})</summary>
                <p className="muted small">The newest eight for a project are given to each new job there.</p>
                <ul className="mission-files">{view.lessons.map((lesson) => <li key={`${lesson.at} ${lesson.text}`}>{lesson.text} <small>{lesson.job}</small></li>)}</ul>
                <button type="button" className="btn small-btn" disabled={!!working} onClick={() => void act("forget", () => api.nightForgetLessons())}>Forget all of it</button>
              </details>
            )}
          </>}
        </div>
        {review && <DiffReview key={review.id} job={review} current={!failed && !working && jobIsCurrent(view, review)}
          warnings={(view?.overlaps[review.id] ?? []).map(overlapText)}
          onClose={() => { setReview(null); void onRefresh(); }}
          onMerge={() => {
            setReview(null);
            void act(`merge ${review.id}`, () => api.nightJob(review.id, "merge"));
          }} />}
      </div>
    </div>
  );
}

const ORDER: NightJob["state"][] = ["needs_you", "ready", "working", "reviewing", "waiting", "set_aside", "merged"];
const rank = (job: NightJob) => ORDER.indexOf(job.state);
