import { useCallback, useEffect, useRef, useState } from "react";
import type { AgentInfo, Conversation } from "./api";
import {
  FORMATS, MAX_AGENTS, MAX_TOPIC, SCHEDULES, ableAgents, blockedReason, clock, dueRoutines, lastRunWords, loadRoutines, localDay,
  markRun, namesWords, normalizeJob, researchMessage, saveRoutines, scheduleWords, upsertRoutine, type ResearchJob,
} from "./research.mjs";
import "./research.css";

/**
 * One id for this run of the app, so an "every start" routine is sent once per start. It is kept
 * for as long as the window lives: the page loads again after a screen-only update and after
 * the demo, and neither is the app starting.
 */
const START_ID = (() => {
  const fresh = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  try {
    const kept = sessionStorage.getItem("consilium.research-start");
    if (kept) return kept;
    sessionStorage.setItem("consilium.research-start", fresh);
  } catch { /* nowhere to keep it: this page load counts as a start */ }
  return fresh;
})();
/** The app settles first: AIs are probed and conversations loaded before anything is sent. */
const START_DELAY_MS = 8000;
const BETWEEN_MS = 4000;
/** Often enough for a routine set for a time of day to start within a minute of it. */
const RECHECK_MS = 60 * 1000;

const storage = () => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

interface Form {
  id: string;
  /** The AI chosen in the tree first, then any others asked the same thing. */
  agents: string[];
  topic: string;
  project: string;
  format: string;
  schedule: string;
  at: string;
  weekdays: boolean;
  conversation: string;
  editing: boolean;
}

/**
 * The Research button: a tree of the connected AIs, a form for the details of a job, and the
 * routines kept on this computer. Jobs are sent as ordinary messages (`send`), so the AI's work
 * is in the chat and goes through the usual approvals.
 */
export function ResearchMenu({ agents, conversations, current, workspace, ready, send, onOpenMessage }: {
  agents: AgentInfo[];
  conversations: Conversation[];
  current: string | null;
  workspace: string | null;
  /** The council and the conversation list are loaded. */
  ready: boolean;
  /** Sends one message to these AIs and gives back its id, so the run can be opened later. */
  send: (conversation: string, text: string, agents: string[]) => Promise<string | undefined>;
  /** Opens a conversation at one message. */
  onOpenMessage: (conversation: string, event: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [routines, setRoutines] = useState<ResearchJob[]>(() => loadRoutines(storage()));
  const [form, setForm] = useState<Form | null>(null);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  // The tree opens over the button, on whichever side has the room.
  const [alignRight, setAlignRight] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const going = useRef(new Set<string>());
  const live = useRef({ agents, conversations, routines, send });
  live.current = { agents, conversations, routines, send };
  const members = agents.filter((agent) => agent.member);
  const nameOf = (id: string) => agents.find((agent) => agent.id === id)?.name ?? id;
  const titleOf = (id: string) => conversations.find((c) => c.id === id)?.title ?? "a deleted conversation";
  const today = localDay();

  const keep = useCallback((next: ResearchJob[]) => {
    setRoutines(next);
    live.current.routines = next;
    if (!saveRoutines(storage(), next)) setNote("The routines could not be saved on this computer.");
  }, []);

  /** Sends one routine now and records that it ran. A failed send is left to be tried again. */
  const run = useCallback(async (routine: ResearchJob) => {
    // The minute's check can come round while a routine is still being sent: it is sent once.
    if (going.current.has(routine.id)) return;
    const to = ableAgents(routine, live.current.agents);
    if (!to.length) throw new Error("none of its AIs can take it now");
    going.current.add(routine.id);
    try {
      const event = await live.current.send(routine.conversation, researchMessage(routine, { routine: true }), to);
      keep(markRun(live.current.routines, routine.id, { today: localDay(), startId: START_ID, now: Date.now(), event: event ?? "" }));
    } finally {
      going.current.delete(routine.id);
    }
  }, [keep]);

  // Routines that are due are sent by themselves: a little after the app starts, and checked
  // again every minute, so one set for a time of day starts then and a daily one still runs when
  // the app is left open overnight.
  useEffect(() => {
    if (!ready) return;
    let stopped = false;
    let sending = false;
    const sendDue = async () => {
      if (sending) return;
      sending = true;
      try {
        const due = dueRoutines(live.current.routines, {
          ...clock(), startId: START_ID, agents: live.current.agents, conversations: live.current.conversations,
        });
        for (const listed of due) {
          if (stopped) return;
          // A round takes a while. One paused, deleted or reworded since it began goes as it is now, or not at all.
          const routine = live.current.routines.find((r) => r.id === listed.id);
          if (!routine?.enabled || blockedReason(routine, live.current.agents, live.current.conversations)) continue;
          try {
            await run(routine);
          } catch (failure) {
            setNote(`A routine could not be sent: ${String(failure)}`);
          }
          await new Promise((done) => window.setTimeout(done, BETWEEN_MS));
        }
      } finally {
        sending = false;
      }
    };
    const first = window.setTimeout(() => void sendDue(), START_DELAY_MS);
    const again = window.setInterval(() => void sendDue(), RECHECK_MS);
    return () => {
      stopped = true;
      window.clearTimeout(first);
      window.clearInterval(again);
    };
  }, [ready, run]);

  useEffect(() => {
    if (!open) return;
    const away = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !form) setOpen(false);
    };
    document.addEventListener("mousedown", away);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("mousedown", away);
      document.removeEventListener("keydown", key);
    };
  }, [open, form]);

  const begin = (agent: string, routine?: ResearchJob) => {
    setError("");
    setForm({
      id: routine?.id ?? "",
      agents: routine ? [agent, ...routine.agents.filter((id) => id !== agent)] : [agent],
      topic: routine?.topic ?? "",
      project: routine?.project ?? workspace ?? "",
      format: routine?.format ?? "summary",
      schedule: routine?.schedule ?? "once",
      at: routine?.at ?? "",
      weekdays: routine?.weekdays ?? false,
      // One whose conversation was deleted moves to the open one, which is the only way to repair it.
      conversation: (routine && conversations.some((c) => c.id === routine.conversation) ? routine.conversation : current) ?? "",
      editing: Boolean(routine),
    });
  };

  const submit = async () => {
    if (!form || busy) return;
    const kept = routines.find((r) => r.id === form.id);
    const made = normalizeJob({
      ...kept,
      ...form,
      id: form.id || (form.schedule === "once" ? "" : crypto.randomUUID()),
    });
    if (!made.job) {
      setError(made.error ?? "This job cannot be sent.");
      return;
    }
    const job = made.job;
    setBusy(true);
    try {
      if (job.schedule === "once") {
        const to = ableAgents(job, agents);
        if (!to.length) {
          setError("None of the chosen AIs can take it now.");
          return;
        }
        await send(job.conversation, researchMessage(job), to);
        if (kept) keep(routines.filter((r) => r.id !== kept.id));
      } else {
        const next = upsertRoutine(routines, job);
        if (!next.routines) {
          setError(next.error ?? "The routine could not be kept.");
          return;
        }
        keep(next.routines);
        // A new routine starts now; an edited one keeps its own timing. It is already kept, so
        // if this first send fails the form now edits it and a second try does not add another.
        if (!form.editing) {
          setForm({ ...form, id: job.id, editing: true });
          await run(job);
        }
      }
      setForm(null);
      setOpen(false);
    } catch (failure) {
      setError(`It could not be sent: ${String(failure)}`);
    } finally {
      setBusy(false);
    }
  };

  const agentName = form ? namesWords(form.agents.map(nameOf)) : "";
  const others = form ? members.filter((agent) => agent.id !== form.agents[0] && agent.available !== false) : [];
  const schedule = SCHEDULES.find((s) => s.id === form?.schedule);
  return (
    <div className="research-menu" ref={rootRef}>
      <button
        type="button"
        className="btn small research-button"
        aria-expanded={open}
        aria-haspopup="dialog"
        title="Give one AI a research job: once, every day, or every time Consilium starts"
        onClick={(event) => {
          const rect = event.currentTarget.getBoundingClientRect();
          setAlignRight(rect.left + 352 > window.innerWidth && rect.right - 352 >= 0);
          setOpen((shown) => !shown);
        }}
      >
        <span aria-hidden="true">⌕</span> Research{routines.length ? ` · ${routines.length}` : ""}
      </button>
      {open && (
        <div className={`research-pop ${alignRight ? "align-right" : ""}`} role="dialog" aria-label="Research jobs">
          <div className="task-pop-head">
            <b>Research</b>
            <span>{routines.length ? `${routines.length} routine${routines.length === 1 ? "" : "s"} on this computer` : "no routines yet"}</span>
          </div>
          {note && <p className="research-note" role="status">{note}</p>}
          <ul className="task-list">
            <li className="task-item">
              <details className="task-tree-item" open>
                <summary className="task-tree-summary" title="Choose the AI that does the job">
                  <span className="task-tree-state" aria-hidden="true">＋</span>
                  <span className="task-text">
                    <span className="task-title">New job</span>
                    <span className="task-meta">Choose an AI, then fill in the details</span>
                  </span>
                  <span className="task-tree-chevron" aria-hidden="true">›</span>
                </summary>
                <div className="task-tree-children" role="group" aria-label="Connected AIs">
                  {members.length === 0 && <span className="task-meta">No AI is in the council yet.</span>}
                  {members.map((agent) => (
                    <button
                      key={agent.id}
                      type="button"
                      className="task-tree-action"
                      disabled={agent.available === false || !current}
                      title={agent.available === false ? `${agent.name} is not available on this computer` : !current ? "Open a conversation first" : `Give ${agent.name} a research job`}
                      onClick={() => begin(agent.id)}
                    >
                      <span aria-hidden="true">{agent.local_model ? "◇" : "◆"}</span>
                      {agent.name}{agent.local_model ? " · local" : ""}{agent.available === false ? " · not available" : ""}
                    </button>
                  ))}
                </div>
              </details>
            </li>
            {routines.map((routine) => {
              const blocked = blockedReason(routine, agents, conversations);
              return (
                <li key={routine.id} className={`task-item ${blocked ? "blocked" : routine.enabled ? "doing" : ""}`}>
                  <details className="task-tree-item">
                    <summary className="task-tree-summary" title={routine.topic}>
                      <span className="task-tree-state" aria-hidden="true">{blocked ? "!" : routine.enabled ? "●" : "○"}</span>
                      <span className="task-text">
                        <span className="task-title">{routine.topic.split("\n")[0]}</span>
                        <span className="task-meta">
                          {namesWords(routine.agents.map(nameOf))} · {scheduleWords(routine)} · {blocked || (routine.enabled ? lastRunWords(routine, today) : "paused")}
                        </span>
                      </span>
                      <span className="task-tree-chevron" aria-hidden="true">›</span>
                    </summary>
                    <div className="task-tree-children" role="group" aria-label="Actions for this routine">
                      <span className="task-meta">Answers go to “{titleOf(routine.conversation)}”.</span>
                      <button
                        type="button"
                        className="task-tree-action"
                        disabled={Boolean(blocked) || busy}
                        onClick={() => {
                          setBusy(true);
                          setNote("");
                          run(routine)
                            .then(() => setOpen(false))
                            .catch((failure) => setNote(`It could not be sent: ${String(failure)}`))
                            .finally(() => setBusy(false));
                        }}
                      >
                        <span aria-hidden="true">▶</span> Send now
                      </button>
                      <button
                        type="button"
                        className="task-tree-action"
                        onClick={() => keep(routines.map((r) => (r.id === routine.id ? { ...r, enabled: !r.enabled } : r)))}
                      >
                        <span aria-hidden="true">{routine.enabled ? "❚❚" : "▶"}</span> {routine.enabled ? "Pause" : "Resume"}
                      </button>
                      {routine.runs.length > 0 && (
                        <details className="task-tree-branch">
                          <summary>
                            <span aria-hidden="true">◷</span>
                            History · {routine.runs.length} run{routine.runs.length === 1 ? "" : "s"}
                            <span className="task-tree-chevron" aria-hidden="true">›</span>
                          </summary>
                          <div className="task-tree-branch-children" role="group" aria-label="Earlier runs of this routine">
                            {routine.runs.map((ran, index) => (
                              <button
                                key={ran.event}
                                type="button"
                                className="task-tree-action"
                                disabled={Boolean(blocked) && blocked.includes("conversation")}
                                title="Open the conversation at this run; the answer is right below it"
                                onClick={() => {
                                  onOpenMessage(routine.conversation, ran.event);
                                  setOpen(false);
                                }}
                              >
                                <span aria-hidden="true">{index === 0 ? "●" : "○"}</span>
                                {new Date(ran.at).toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" })}
                                {index === 0 ? " · latest" : ""}
                              </button>
                            ))}
                          </div>
                        </details>
                      )}
                      <button type="button" className="task-tree-action" onClick={() => begin(routine.agents[0], routine)}>
                        <span aria-hidden="true">✎</span> Change the details
                      </button>
                      <button type="button" className="task-tree-action research-delete" onClick={() => keep(routines.filter((r) => r.id !== routine.id))}>
                        <span aria-hidden="true">✕</span> Delete
                      </button>
                    </div>
                  </details>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {form && (
        <div className="modal-backdrop feature-request-backdrop" onClick={() => !busy && setForm(null)}>
          <form
            className="modal feature-request-modal research-form"
            role="dialog"
            aria-modal="true"
            aria-labelledby="research-form-title"
            onClick={(event) => event.stopPropagation()}
            onKeyDown={(event) => {
              // Escape closes this form only, not whatever is listening behind it.
              if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!busy) setForm(null); }
            }}
            onSubmit={(event) => {
              event.preventDefault();
              void submit();
            }}
          >
            <h2 id="research-form-title">Research job for {agentName}</h2>
            <p className="muted small">
              {agentName} first says what it understood and what it is adjusting, then carries the job out in “{titleOf(form.conversation)}”.
            </p>
            <label className="feature-request-field">
              <span>What should {agentName} find out?</span>
              <textarea
                autoFocus
                rows={5}
                maxLength={MAX_TOPIC}
                value={form.topic}
                disabled={busy}
                onChange={(event) => setForm({ ...form, topic: event.target.value })}
                placeholder="Example: Check this project's dependencies for known security flaws and say which to update first."
              />
            </label>
            <label className="feature-request-field">
              <span>Project folder (optional)</span>
              <input
                value={form.project}
                maxLength={400}
                disabled={busy}
                onChange={(event) => setForm({ ...form, project: event.target.value })}
                placeholder="The folder or project this is about"
              />
            </label>
            <label className="feature-request-field">
              <span>Hand back</span>
              <select value={form.format} disabled={busy} onChange={(event) => setForm({ ...form, format: event.target.value })}>
                {FORMATS.map((format) => <option key={format.id} value={format.id}>{format.label}</option>)}
              </select>
            </label>
            {others.length > 0 && (
              <fieldset className="research-when" disabled={busy}>
                <legend>Also ask (each answers on its own)</legend>
                {others.map((agent) => (
                  <label key={agent.id}>
                    <input
                      type="checkbox"
                      checked={form.agents.includes(agent.id)}
                      disabled={!form.agents.includes(agent.id) && form.agents.length >= MAX_AGENTS}
                      onChange={(event) => setForm({
                        ...form,
                        agents: event.target.checked ? [...form.agents, agent.id] : form.agents.filter((id) => id !== agent.id),
                      })}
                    />
                    {agent.name}
                  </label>
                ))}
              </fieldset>
            )}
            <fieldset className="research-when" disabled={busy}>
              <legend>How often</legend>
              {SCHEDULES.map((choice) => (
                <label key={choice.id}>
                  <input
                    type="radio"
                    name="research-schedule"
                    value={choice.id}
                    checked={form.schedule === choice.id}
                    onChange={() => setForm({ ...form, schedule: choice.id })}
                  />
                  {choice.label}
                </label>
              ))}
            </fieldset>
            {form.schedule === "daily" && (
              <div className="research-time">
                <label>
                  Not before
                  <input type="time" value={form.at} disabled={busy} onChange={(event) => setForm({ ...form, at: event.target.value })} />
                </label>
                <label>
                  <input type="checkbox" checked={form.weekdays} disabled={busy} onChange={(event) => setForm({ ...form, weekdays: event.target.checked })} />
                  Weekdays only
                </label>
              </div>
            )}
            <p className="muted small">
              {schedule?.note}
              {form.schedule !== "once" && ` Each time it uses some of the allowance of ${agentName}. It is kept on this computer only, and you can pause or delete it from the Research button.`}
            </p>
            {error && <p className="error small" role="alert">{error}</p>}
            <div className="row end">
              <button type="button" className="btn ghost" disabled={busy} onClick={() => setForm(null)}>Cancel</button>
              <button type="submit" className="btn primary" disabled={busy || !form.topic.trim()}>
                {form.editing ? "Save" : form.schedule === "once" ? `Send to ${agentName}` : "Save and send now"}
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
}
