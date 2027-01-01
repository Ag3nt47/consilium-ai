import { useEffect, useRef, useState } from "react";
import { api, onTaskBoardChanged, type TaskItem } from "./api";
import { upgradeQueue, type parseUpgradeProgress } from "./upgrade-progress.mjs";
import "./upgrade-queue.css";

type Document = ReturnType<typeof parseUpgradeProgress>[number];

export function UpgradeQueue({ doc, conversation }: { doc: Document; conversation: string | null }) {
  const [open, setOpen] = useState(false);
  const [revision, setRevision] = useState(0);
  const [board, setBoard] = useState<TaskItem[] | null>(null);
  const [filter, setFilter] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState("");
  const [failed, setFailed] = useState("");
  const submitting = useRef(false);

  // Keep headings in the DOM for Settings search. Only open documents read the board.
  useEffect(() => {
    if (!open || !conversation) return;
    let active = true;
    const unlisten = onTaskBoardChanged(() => { if (active) setRevision((n) => n + 1); }).catch(() => undefined);
    return () => { active = false; void unlisten.then((stop) => stop?.()); };
  }, [open, conversation]);
  useEffect(() => {
    if (!open || !conversation) { setBoard(null); return; }
    let active = true;
    api.tasksGet(conversation).then(({ tasks }) => {
      if (active) { setBoard(tasks); setFailed(""); }
    }, (error) => {
      if (active) { setBoard(null); setFailed(String(error)); }
    });
    return () => { active = false; };
  }, [conversation, open, revision]);

  const statuses = [...new Set(doc.remaining.map(({ status }) => status))];
  const rows = upgradeQueue(doc, board ?? []).filter((row) => !filter || filter === row.status);
  const available = rows.flatMap(({ task, key }) => !task && key ? [key] : []);
  const chosen = available.filter((key) => selected.includes(key));
  const ready = !!conversation && !!board && !pending;
  async function stage() {
    if (!ready || !conversation || !chosen.length || submitting.current) return;
    submitting.current = true;
    setPending(true);
    setNotice("");
    try {
      const { added, skipped } = await api.tasksStagePlan(conversation, chosen.join("\n"), "normal");
      setSelected([]);
      setNotice(`${added} added to the shared board. ${skipped} duplicates skipped.`);
      setBoard(null);
      setRevision((n) => n + 1);
    } catch (error) {
      setNotice(`Could not stage the tasks. ${String(error)}`);
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }
  return (
    <details className="upgrade-plan upgrade-queue" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{doc.title} ({doc.remaining.length})</summary>
      <p className="muted">{conversation
        ? "Add unassigned tasks to the shared board. Linked computers see them too. Board activity does not change the verified total."
        : "Open a local conversation to add tasks to the shared board."}</p>
      {failed && <p role="alert">{failed} <button type="button" className="link" onClick={() => setRevision((n) => n + 1)}>Retry</button></p>}
      {statuses.length > 1 && <label className="upgrade-queue-filter">
        Show tasks
        <select value={filter} disabled={pending} onChange={(event) => {
          setFilter(event.currentTarget.value);
          setSelected([]);
        }}>
          <option value="">All ({doc.remaining.length})</option>
          {statuses.map((status) => (
            <option key={status} value={status}>{status} ({doc.remaining.filter((row) => row.status === status).length})</option>
          ))}
        </select>
      </label>}
      {conversation && <div className="upgrade-queue-actions">
        <button type="button" className="btn small-btn" disabled={!ready || !available.length}
          onClick={() => setSelected(chosen.length === available.length ? [] : available)}>
          {chosen.length && chosen.length === available.length ? "Clear selection" : "Select available"}
        </button>
        <button type="button" className="btn primary small-btn" disabled={!ready || !chosen.length || chosen.length > 100}
          onClick={() => void stage()}>{pending ? "Adding…" : `Add to shared board (${chosen.length})`}</button>
      </div>}
      {notice && <p role="status">{notice}</p>}
      <ul className="upgrade-plan-document">
        {rows.map(({ title, status, key, task }) => (
          <li key={title}>
            <label>
              {conversation && <input type="checkbox" checked={!!key && !task && selected.includes(key)}
                disabled={!ready || !key || !!task} onChange={(event) => {
                  const checked = event.currentTarget.checked;
                  if (key) setSelected((before) => checked ? [...before, key] : before.filter((id) => id !== key));
                }} />}
              <span>{title} · {status}
                {task && <small>Board #{task.id} · {task.status}{task.owner ? ` · ${task.owner}` : ""}</small>}
                {!key && <small>Too long for a board title. Stage a shorter task manually.</small>}
              </span>
            </label>
          </li>
        ))}
      </ul>
    </details>
  );
}
