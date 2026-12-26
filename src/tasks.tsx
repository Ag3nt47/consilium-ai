import { useEffect, useState, type CSSProperties } from "react";
import { api, onTaskBoardChanged, type TaskBoard, type TaskItem, type TaskOp, type TaskPriority } from "./api";
import { participantColor } from "./chat-highlights.mjs";

const STATUS_LABEL: Record<TaskItem["status"], string> = {
  todo: "open",
  doing: "doing",
  blocked: "blocked",
  done: "done",
};
const PRIORITY_RANK: Record<TaskPriority, number> = { high: 0, normal: 1, low: 2 };
const PRIORITIES = ["high", "normal", "low"] as const;
const EFFORTS = ["light", "normal", "heavy"] as const;

function StageTaskPlan({ conversation, onStaged }: { conversation: string; onStaged: () => void }) {
  const [plan, setPlan] = useState("");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [running, setRunning] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");

  async function stage() {
    if (running || !plan.trim()) return;
    setRunning(true);
    setNotice("");
    setError("");
    try {
      const { added, skipped } = await api.tasksStagePlan(conversation, plan, priority);
      setPlan("");
      setNotice(`${added} staged${skipped ? ` · ${skipped} ${skipped === 1 ? "duplicate" : "duplicates"} skipped` : ""}.`);
      if (added) onStaged();
    } catch (failure) {
      setError(String(failure));
    } finally {
      setRunning(false);
    }
  }

  return (
    <details className="task-stage">
      <summary>Stage a task list</summary>
      <p className="muted small">Paste up to 100 tasks, one per line. Tasks stay unassigned when staged.</p>
      <textarea aria-label="Task plan" rows={4} value={plan} disabled={running}
        onChange={(event) => setPlan(event.target.value)} />
      <div className="row gap-sm">
        <select aria-label="Task plan priority" value={priority} disabled={running}
          onChange={(event) => {
            const selected = PRIORITIES.find((entry) => entry === event.target.value);
            if (selected) setPriority(selected);
          }}>
          <option value="high">High</option>
          <option value="normal">Normal</option>
          <option value="low">Low</option>
        </select>
        <button className="btn small" type="button" onClick={stage} disabled={running || !plan.trim()}>
          {running ? "Staging…" : "Stage tasks"}
        </button>
      </div>
      {notice && <p role="status">{notice}</p>}
      {error && <p className="task-error" role="alert">{error}</p>}
    </details>
  );
}

/**
 * The network-wide checklist. Every conversation and linked computer reads this same board.
 * AIs change it with TASK: lines; the human changes it here.
 */
export function TaskBoardPanel({
  conversation,
  people,
}: {
  conversation: string | null;
  people: { id: string; name: string }[];
}) {
  const [board, setBoard] = useState<TaskBoard>({ tasks: [], next: 0 });
  // Pinned open by a click; otherwise it opens while the pointer or keyboard focus is on it.
  const [pinned, setPinned] = useState(false);
  // Closed by a click: hover and focus don't reopen it until the pointer leaves, so the second
  // click really closes it instead of leaving the hover peek showing.
  const [closed, setClosed] = useState(false);
  const [title, setTitle] = useState("");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [adding, setAdding] = useState(false);
  const [error, setError] = useState("");
  const [loadError, setLoadError] = useState("");
  const [refresh, setRefresh] = useState(0);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    onTaskBoardChanged(() => setRefresh((value) => value + 1))
      .then((remove) => {
        if (disposed) remove();
        else unlisten = remove;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!conversation) return;
    let active = true;
    api.tasksGet(conversation).then((snapshot) => {
      if (!active) return;
      setBoard(snapshot);
      setLoadError("");
    }).catch((e) => { if (active) setLoadError(`Couldn't read the task list: ${e}`); });
    return () => { active = false; };
  }, [conversation, refresh]);

  if (!conversation) return null;

  const apply = (op: TaskOp) =>
    api
      .tasksApply(conversation, op)
      .then((snapshot) => {
        setBoard(snapshot);
        setError("");
        return true;
      })
      .catch((e) => {
        setError(String(e));
        return false;
      });

  const nameOf = (id?: string | null) => (id ? people.find((p) => p.id === id)?.name ?? (id === "human" ? "You" : id) : "");
  const done = board.tasks.filter((t) => t.status === "done").length;
  const total = board.tasks.length;
  const pct = total ? Math.round((done * 100) / total) : 0;
  const order = { doing: 0, todo: 1, blocked: 2, done: 3 } as const;
  const tasks = [...board.tasks].sort((a, b) => order[a.status] - order[b.status]
    || (a.status === "done" ? 0 : PRIORITY_RANK[a.priority ?? "normal"] - PRIORITY_RANK[b.priority ?? "normal"])
    || a.id - b.id);
  const current = tasks.find((t) => t.status !== "done");

  return (
    <div
      className={`task-float${pinned ? " pinned" : ""}${closed ? " closed" : ""}`}
      onMouseLeave={() => setClosed(false)}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          setPinned(false);
          setClosed(true);
          (document.activeElement as HTMLElement | null)?.blur();
        }
      }}
    >
      <button
        className="task-chip"
        onClick={() => {
          // Keyboard focus would reopen it through :focus-within once the pointer leaves.
          if (pinned) (document.activeElement as HTMLElement | null)?.blur();
          setClosed(pinned);
          setPinned(!pinned);
        }}
        aria-expanded={pinned}
        title={pinned ? "Close the task checklist" : "Task checklist shared by every conversation and linked computer"}
      >
        <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
          <rect x="5" y="4" width="14" height="17" rx="2" />
          <rect x="9" y="2" width="6" height="4" rx="1" />
          <path d="M9 12l2 2 4-4" />
        </svg>
        <span className="task-chip-count">{total ? `${pct}%` : "0"}</span>
        {total > 0 && (
          <span className="task-chip-ring" aria-hidden style={{ "--pct": `${pct}%` } as CSSProperties} />
        )}
      </button>
      <div className="task-pop" role="dialog" aria-label="Network-wide task checklist">
        <div className="task-pop-head">
          <b>Tasks</b>
          <span title={`${done} of ${total} tasks done`}>{total ? `${done} of ${total} done · ${pct}%` : "none yet"}</span>
        </div>
        {total > 0 && (
          <div className="task-progress" aria-hidden>
            <div style={{ width: `${pct}%` }} />
          </div>
        )}
        {current && (
          <div className={`task-current ${current.status}`}>
            <span className="task-current-label">{current.status === "doing" ? "Now" : current.status === "blocked" ? "Blocked" : "Next"}</span>
            #{current.id} {current.title}
            {current.owner ? <span className="task-current-owner"> · {nameOf(current.owner)}</span> : null}
          </div>
        )}
        <>
          <ul className="task-list">
            {tasks.map((t) => (
              <li key={t.id} className={`task-item ${t.status}`}>
                <details className="task-tree-item">
                  <summary
                    className="task-tree-summary"
                    title={t.note ? `Blocked: ${t.note}` : `Open actions for task ${t.id}`}
                  >
                    <span className="task-tree-state" aria-hidden="true">
                      {t.status === "done" ? "✓" : t.status === "doing" ? "●" : t.status === "blocked" ? "!" : "○"}
                    </span>
                    <span className="task-text">
                      <span className="task-title">#{t.id} {t.title}</span>
                      <span className="task-meta">
                        {t.owner && <span className="task-dot" style={{ backgroundColor: participantColor(t.owner, people) }} />}
                        {STATUS_LABEL[t.status]}
                        {t.priority && t.priority !== "normal" ? ` · ${t.priority} priority` : ""}
                        {t.effort && t.effort !== "normal" ? ` · ${t.effort} effort` : ""}
                        {t.owner ? ` · ${nameOf(t.owner)}` : ""}
                      </span>
                    </span>
                    <span className="task-tree-chevron" aria-hidden="true">›</span>
                  </summary>
                  <div className="task-tree-children" role="group" aria-label={`Actions for task ${t.id}`}>
                    <button
                      type="button"
                      className="task-tree-action"
                      onClick={() => void apply(t.status === "done" ? { op: "reopen", task: `#${t.id}` } : { op: "done", task: `#${t.id}` })}
                    >
                      <span aria-hidden="true">{t.status === "done" ? "↺" : "✓"}</span>
                      {t.status === "done" ? "Reopen task" : "Mark done"}
                    </button>
                    <details className="task-tree-branch">
                      <summary>
                        <span aria-hidden="true">♟</span>
                        Assign{t.owner ? ` · ${nameOf(t.owner)}` : ""}
                        <span className="task-tree-chevron" aria-hidden="true">›</span>
                      </summary>
                      <div className="task-tree-branch-children" role="group" aria-label={`Assign task ${t.id}`}>
                        {people.map((p) => (
                          <button
                            key={p.id}
                            type="button"
                            className="task-tree-action"
                            disabled={t.owner === p.id}
                            onClick={() => void apply({ op: "hand", task: `#${t.id}`, to: p.id })}
                          >
                            <span className="task-dot" style={{ backgroundColor: participantColor(p.id, people) }} aria-hidden="true" />
                            {p.name}{t.owner === p.id ? " · current" : ""}
                          </button>
                        ))}
                      </div>
                    </details>
                    <details className="task-tree-branch">
                      <summary>
                        <span aria-hidden="true">◆</span>
                        Priority · {t.priority ?? "normal"}
                        <span className="task-tree-chevron" aria-hidden="true">›</span>
                      </summary>
                      <div className="task-tree-branch-children" role="group" aria-label={`Set priority for task ${t.id}`}>
                        {PRIORITIES.map((nextPriority) => (
                          <button
                            key={nextPriority}
                            type="button"
                            className="task-tree-action"
                            disabled={(t.priority ?? "normal") === nextPriority}
                            onClick={() => void apply({ op: "priority", task: `#${t.id}`, priority: nextPriority })}
                          >
                            <span aria-hidden="true">{(t.priority ?? "normal") === nextPriority ? "✓" : "○"}</span>
                            {nextPriority[0].toUpperCase() + nextPriority.slice(1)}
                          </button>
                        ))}
                      </div>
                    </details>
                    <details className="task-tree-branch">
                      <summary>
                        <span aria-hidden="true">◈</span>
                        Effort · {t.effort ?? "normal"}
                        <span className="task-tree-chevron" aria-hidden="true">›</span>
                      </summary>
                      <div className="task-tree-branch-children" role="group" aria-label={`Set effort for task ${t.id}`}>
                        {EFFORTS.map((nextEffort) => (
                          <button
                            key={nextEffort}
                            type="button"
                            className="task-tree-action"
                            disabled={(t.effort ?? "normal") === nextEffort}
                            onClick={() => void apply({ op: "effort", task: `#${t.id}`, effort: nextEffort })}
                          >
                            <span aria-hidden="true">{(t.effort ?? "normal") === nextEffort ? "✓" : "○"}</span>
                            {nextEffort[0].toUpperCase() + nextEffort.slice(1)}
                          </button>
                        ))}
                      </div>
                    </details>
                    <button
                      type="button"
                      className="task-tree-action danger"
                      disabled={t.status !== "done"}
                      title={t.status === "done" ? "Remove this completed task" : "Complete this task before removing it"}
                      onClick={() => {
                        if (t.status !== "done") setError("Complete this task before removing it from the shared board.");
                        else void apply({ op: "drop", task: `#${t.id}` });
                      }}
                    >
                      <span aria-hidden="true">×</span>
                      {t.status === "done" ? "Remove completed task" : "Complete before removing"}
                    </button>
                  </div>
                </details>
              </li>
            ))}
          </ul>
          <form
            className="task-add"
            onSubmit={async (e) => {
              e.preventDefault();
              const t = title.trim();
              if (!t || adding) return;
              setAdding(true);
              if (await apply({ op: "add", title: t, priority })) setTitle("");
              setAdding(false);
            }}
          >
            <input
              value={title}
              disabled={adding}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="Add a task…"
              title="Add a task for any AI to take; they see the list every turn"
            />
            <select aria-label="New task priority" value={priority} disabled={adding}
              onChange={(e) => {
                const selected = PRIORITIES.find((entry) => entry === e.target.value);
                if (selected) setPriority(selected);
              }}>
              <option value="high">High</option>
              <option value="normal">Normal</option>
              <option value="low">Low</option>
            </select>
            <button className="btn small" type="submit" disabled={adding || !title.trim()}>Add</button>
          </form>
          <StageTaskPlan key={conversation} conversation={conversation} onStaged={() => setRefresh((value) => value + 1)} />
          {error && <div className="task-error">{error}</div>}
          {loadError && <div className="task-error">{loadError}</div>}
        </>
      </div>
    </div>
  );
}
