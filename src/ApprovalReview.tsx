import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import type { WaitingItem } from "./approval-inbox.mjs";
import { commandIsCurrent, toolIsCurrent, patchIsComplete, verifyMerge, type Changes } from "./approval-review.mjs";
import { needsAdmin, shellName } from "./commands";
import { clockNow, folderText, jobStatus, type NightJob } from "./night-shift.mjs";
import { SideBySide } from "./SideBySide";
import "./approval-review.css";

// The native dialog keeps keyboard focus inside this review and restores it to the opener.
// Escape only closes the review. A late check cannot act after dismissal or invalidation.
function ReviewDialog({ title, children, current, approve, check, onDecide, onClose, onShow, deny }: {
  title: string;
  children: ReactNode;
  current: boolean;
  approve?: string;
  check: () => Promise<boolean>;
  onDecide: (approved: boolean) => void;
  onClose: () => void;
  onShow?: () => void;
  deny?: boolean;
}) {
  const titleId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const submitting = useRef(false);
  const valid = useRef(current);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState("");

  useLayoutEffect(() => {
    const window = dialog.current!;
    window.showModal();
    return () => window.close();
  }, []);
  useLayoutEffect(() => {
    if (!current) valid.current = false;
  }, [current]);

  async function submit(approved: boolean) {
    if (!approve || !valid.current || submitting.current || error) return;
    submitting.current = true;
    setChecking(true);
    try {
      if (!(await check())) {
        setError("This item changed or is no longer waiting. Close this review and check the list again.");
        return;
      }
      if (valid.current && dialog.current?.open) onDecide(approved);
    } catch (failure) {
      setError(`Could not verify this item. ${failure}`);
    } finally {
      submitting.current = false;
      setChecking(false);
    }
  }

  const stale = !current || !valid.current;
  const disabled = checking || stale || !!error;
  return (
    <dialog ref={dialog} className="modal approval-review" aria-labelledby={titleId}
      onKeyDown={(event) => { if (event.key === "Escape") event.stopPropagation(); }}
      onCancel={(event) => { event.preventDefault(); onClose(); }}>
      <h2 id={titleId}>{title}</h2>
      <div className="approval-review-body">{children}</div>
      {(stale || error) && <p className="error-text" role="alert">{error || "This item changed or could not be verified. Reopen it from the list."}</p>}
      <div className="approval-review-actions">
        <button type="button" className="btn ghost" onClick={onClose}>Back</button>
        {onShow && <button type="button" className="btn" disabled={checking} onClick={onShow}>Show in chat</button>}
        {checking && <span role="status" className="muted small">Checking for changes…</span>}
        {deny && <button type="button" className="btn deny" disabled={disabled} onClick={() => void submit(false)}>Deny</button>}
        {approve && <button type="button" className="btn primary" disabled={disabled} onClick={() => void submit(true)}>{approve}</button>}
      </div>
    </dialog>
  );
}

export function CommandReview({ conversation, title, sender, item, current, onDecide, onClose }: {
  conversation: string; title: string; sender: string; item: WaitingItem; current: boolean;
  onDecide: (approved: boolean) => void; onClose: () => void;
}) {
  return (
    <ReviewDialog title="Review command" approve="Run once" deny current={current}
      check={async () => commandIsCurrent(await api.waitingApprovals(), conversation, item)}
      onDecide={onDecide} onClose={onClose}>
      <strong>{title}</strong>
      <p className="muted small">{sender} · {shellName(item.label) ?? item.label} · This computer</p>
      <p className="muted small">Message {item.event} · Command {item.index + 1}</p>
      {needsAdmin(item.text) && <p className="approval-risk">This command requests administrator privileges.</p>}
      {item.risk && <p className="approval-risk">{item.risk}</p>}
      <pre tabIndex={0} aria-label="Command to run"><code>{item.text}</code></pre>
      <p className="muted small">The result goes back to the conversation. Run once leaves automatic approvals unchanged.</p>
    </ReviewDialog>
  );
}

export function ToolReview({ conversation, title, sender, item, current, onDecide, onClose, onShow }: {
  conversation: string; title: string; sender: string; item: WaitingItem; current: boolean;
  onDecide: (approved: boolean) => void; onClose: () => void; onShow: () => void;
}) {
  return (
    <ReviewDialog title="Review tool call" approve="Run once" deny current={current}
      check={async () => toolIsCurrent(await api.waitingApprovals(), conversation, item)}
      onDecide={onDecide} onClose={onClose} onShow={onShow}>
      <strong>{title}</strong>
      <p className="muted small">{sender} · Message {item.event} · Box {item.index + 1}</p>
      <p>Server / tool · <code>{item.label}</code></p>
      {item.risk && <p className="approval-risk">{item.risk}</p>}
      <pre tabIndex={0} aria-label="Tool arguments"><code>{item.text}</code></pre>
      <p>{item.label === "aurelia / gods_eye_view"
        ? "Run once sends this query to Aurelia. Its reply will be saved in the chat and shared with the requesting AI."
        : "Run once sends these arguments to the MCP server. The result is saved in the chat and shared with the requesting AI."}</p>
      <p className="muted small">Deny tells the AI the call was refused. Neither choice changes automatic approvals.</p>
    </ReviewDialog>
  );
}

export function DiffReview({ job, current, warnings, onMerge, onClose }: {
  job: NightJob; current: boolean; warnings: string[]; onMerge: () => void; onClose: () => void;
}) {
  const [changes, setChanges] = useState<Changes | null>(null);
  const [error, setError] = useState("");
  const [raw, setRaw] = useState(false);
  useEffect(() => {
    let active = true;
    api.nightChanges(job.id).then((value) => { if (active) setChanges(value); },
      (why) => { if (active) setError(String(why)); });
    return () => { active = false; };
  }, [job.id]);

  const ready = job.state === "ready";
  return (
    <ReviewDialog title="Review changes" current={current}
      approve={ready && patchIsComplete(changes) ? "Merge reviewed changes" : undefined}
      check={() => changes ? verifyMerge(job, changes, () => api.nightShift(clockNow()), api.nightChanges) : Promise.resolve(false)}
      onDecide={onMerge} onClose={onClose}>
      <strong>{job.title}</strong>
      <p className="muted small"><code>{folderText(job.project)}</code> · {jobStatus(job).text}
        {job.commit && <> · <code title={job.commit}>{job.commit.slice(0, 12)}</code></>}</p>
      <p className="small">Checks · {job.checks || "No results reported"}</p>
      {job.review && <p className="small">Review by {job.review.by} · {job.review.passed ? "Passed" : "Needs changes"} {job.review.said}</p>}
      {job.why && <p className="small">{job.why}</p>}
      {warnings.map((warning) => <p key={warning} className="approval-risk">{warning}</p>)}
      {error ? <p role="alert" className="error-text">{error}</p> : !changes ? <p role="status">Reading changes…</p> : (
        <>
          {ready && !patchIsComplete(changes) && <p className="approval-risk" role="alert">
            A full text diff is unavailable. Inspect the branch in Git before merging.
          </p>}
          {changes.patch && <button type="button" className="btn small-btn" onClick={() => setRaw(!raw)}>
            {raw ? "Show side by side" : "Show Git patch"}
          </button>}
          {raw ? <pre tabIndex={0}><code>{changes.patch}</code></pre> : <SideBySide patch={changes.patch} cut={changes.cut} />}
        </>
      )}
      {ready && <p className="muted small">Merge adds these changes to the checked-out branch. Back keeps the job on its own branch.</p>}
    </ReviewDialog>
  );
}
