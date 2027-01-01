import { useEffect, useRef, useState } from "react";
import { senderName, type AgentInfo } from "./api";
import {
  inboxSummary, itemKey, kindName, waitedFor, type InboxReview, type WaitingApprovals, type WaitingGroup, type WaitingItem,
} from "./approval-inbox.mjs";
import { CommandReview, ToolReview } from "./ApprovalReview";
import { commandIsCurrent, toolIsCurrent } from "./approval-review.mjs";
import "./approval-inbox.css";

function Row({ group, item, agents, busy, error, onDecide, onReview, onShow }: {
  group: WaitingGroup;
  item: WaitingItem;
  agents: AgentInfo[];
  busy: boolean;
  error?: string;
  onDecide: (approved: boolean) => void;
  onReview: () => void;
  onShow: () => void;
}) {
  const what = kindName(item.kind);
  const about = `${what} from ${senderName(item.sender, agents)} in ${group.title}`;
  return (
    <li className="approval-row" aria-label={about}>
      <div className="approval-row-head">
        <span className="approval-kind">{what}</span>
        <span>{senderName(item.sender, agents)}</span>
        {item.label && <code>{item.label}</code>}
        <small>{waitedFor(item.ts, Date.now())}</small>
      </div>
      {item.kind === "request" ? <p>{item.text}</p> : <pre><code>{item.text}</code></pre>}
      {item.risk && <p className="approval-risk">Look closely: {item.risk}.</p>}
      {error && <p className="error-text" role="alert">{error}</p>}
      <div className="request-actions">
        {item.kind === "command" || item.kind === "tool" ? (
          <button type="button" className="btn small-btn" disabled={busy || item.linked} onClick={onReview}>
            {busy ? "Working…" : item.kind === "tool" ? "Review tool call" : "Review command"}
          </button>
        ) : item.kind === "request" && (
          <>
            <button type="button" className="btn small-btn approve" disabled={busy} onClick={() => onDecide(true)}>
              {busy ? "Working…" : "Approve"}
            </button>
            <button type="button" className="btn small-btn deny" disabled={busy} onClick={() => onDecide(false)}>Deny</button>
          </>
        )}
        <button type="button" className="btn small-btn" onClick={onShow}
          title={item.kind === "control" ? "Window control is reviewed in its conversation, where you choose the window" : "Open the conversation at this message, to read around it or reply"}>
          Show in chat
        </button>
      </div>
    </li>
  );
}

/** Everything waiting, in one place. Each answer uses the same command as the item's own card. */
export function ApprovalInbox({ initialReview, waiting, failed, agents, onDecide, onShow, onRefresh, onClose }: {
  initialReview?: InboxReview | null;
  waiting: WaitingApprovals | null;
  failed: string;
  agents: AgentInfo[];
  onDecide: (conversation: string, item: WaitingItem, approved: boolean) => Promise<unknown>;
  onShow: (conversation: string, event: string) => void;
  onRefresh: () => void;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [review, setReview] = useState<InboxReview | null>(initialReview ?? null);
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    return () => before?.focus?.();
  }, []);
  // An answered row takes its focused button with it: the panel takes the focus back, so the
  // keyboard, and Escape with it, keeps working.
  useEffect(() => {
    if (document.activeElement === document.body) panel.current?.focus();
  }, [waiting, busy]);

  async function decide(group: WaitingGroup, item: WaitingItem, approved: boolean) {
    const key = itemKey(group.conversation, item);
    if (busy.has(key)) return;
    setBusy((now) => new Set(now).add(key));
    setErrors(({ [key]: _gone, ...rest }) => rest);
    try {
      await onDecide(group.conversation, item, approved);
    } catch (error) {
      setErrors((now) => ({ ...now, [key]: String(error) }));
    } finally {
      setBusy((now) => { const next = new Set(now); next.delete(key); return next; });
      onRefresh();
    }
  }

  const Review = review?.item.kind === "tool" ? ToolReview : CommandReview;
  const isCurrent = review?.item.kind === "tool" ? toolIsCurrent : commandIsCurrent;
  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="modal approval-inbox" role="dialog" aria-modal="true" aria-label="Waiting for you" tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
        <div className="approval-inbox-head">
          <h2>Waiting for you</h2>
          <button type="button" className="btn small-btn" onClick={onClose}>Close</button>
        </div>
        <p className="muted small" aria-live="polite">{inboxSummary(waiting)}</p>
        {failed && <p className="error-text" role="alert">Couldn't read what is waiting: {failed}{" "}
          <button type="button" className="btn small-btn" onClick={onRefresh}>Retry</button></p>}
        <div className="approval-inbox-list">
          {waiting?.groups.map((group) => (
            <section key={group.conversation} aria-label={group.title}>
              <h3>{group.title}{group.auto_run && <small> · Auto-run is on here: most items are answered without a click</small>}</h3>
              <ul>
                {group.items.map((item) => {
                  const key = itemKey(group.conversation, item);
                  return (
                    <Row key={key} group={group} item={item} agents={agents} busy={busy.has(key)} error={errors[key]}
                      onReview={() => setReview({ group, item })}
                      onDecide={(approved) => void decide(group, item, approved)} onShow={() => onShow(group.conversation, item.event)} />
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
        {review && <Review conversation={review.group.conversation} title={review.group.title}
          sender={senderName(review.item.sender, agents)} item={review.item}
          current={!failed && !busy.has(itemKey(review.group.conversation, review.item))
            && isCurrent(waiting, review.group.conversation, review.item)}
          onShow={() => { setReview(null); onShow(review.group.conversation, review.item.event); }}
          onClose={() => { setReview(null); onRefresh(); }}
          onDecide={(approved) => { setReview(null); void decide(review.group, review.item, approved); }} />}
      </div>
    </div>
  );
}
