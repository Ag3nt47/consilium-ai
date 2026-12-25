import { useCallback, useEffect, useRef, useState } from "react";
import { api, onEvent, senderName, type AgentInfo } from "./api";
import {
  badge, inboxSummary, itemKey, kindName, waitedFor, type WaitingApprovals, type WaitingGroup, type WaitingItem,
} from "./approval-inbox.mjs";
import "./approval-inbox.css";

/** A burst of messages is read once, a moment after it ends. */
const SETTLE_MS = 700;
/** Items also leave by themselves: they go stale, or another window answers them. */
const REFRESH_MS = 60_000;

/** What waits for the person in every conversation, kept up to date while the app is open. */
export function useWaitingApprovals(): { waiting: WaitingApprovals | null; refresh: () => void; failed: string } {
  const [waiting, setWaiting] = useState<WaitingApprovals | null>(null);
  const [failed, setFailed] = useState("");
  const timer = useRef<number | undefined>(undefined);
  const newest = useRef(0);
  const read = useCallback(() => {
    const mine = ++newest.current;
    api.waitingApprovals()
      .then((next) => { if (mine === newest.current) { setWaiting(next); setFailed(""); } })
      .catch((error) => { if (mine === newest.current) setFailed(String(error)); });
  }, []);
  const refresh = useCallback(() => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(read, SETTLE_MS);
  }, [read]);
  useEffect(() => {
    read();
    // Its own function each time: a development remount removes the first subscription after adding the second.
    const stop = onEvent(() => refresh());
    const every = window.setInterval(read, REFRESH_MS);
    return () => {
      void stop.then((unlisten) => unlisten());
      window.clearInterval(every);
      window.clearTimeout(timer.current);
      newest.current += 1;
    };
  }, [read, refresh]);
  return { waiting, refresh, failed };
}

export function ApprovalInboxButton({ total, onOpen }: { total: number; onOpen: () => void }) {
  if (!total) return null;
  return (
    <button type="button" className="btn wide approval-inbox-open" onClick={onOpen}
      title="Requests, commands and tool calls waiting for you, in every conversation">
      Waiting for you <span className="approval-inbox-badge">{badge(total)}</span>
    </button>
  );
}

function Row({ group, item, agents, busy, error, onDecide, onShow }: {
  group: WaitingGroup;
  item: WaitingItem;
  agents: AgentInfo[];
  busy: boolean;
  error?: string;
  onDecide: (approved: boolean) => void;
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
        {item.kind !== "control" && (
          <>
            <button type="button" className="btn small-btn approve" disabled={busy} onClick={() => onDecide(true)}>
              {busy ? "Working…" : item.kind === "request" ? "Approve" : "Run"}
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
export function ApprovalInbox({ waiting, failed, agents, onDecide, onShow, onRefresh, onClose }: {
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

  return (
    <div className="modal-backdrop" onMouseDown={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <div ref={panel} className="modal approval-inbox" role="dialog" aria-modal="true" aria-label="Waiting for you" tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } }}>
        <div className="approval-inbox-head">
          <h2>Waiting for you</h2>
          <button type="button" className="btn small-btn" onClick={onClose}>Close</button>
        </div>
        <p className="muted small" aria-live="polite">{inboxSummary(waiting)}</p>
        {failed && <p className="error-text" role="alert">Couldn't read what is waiting: {failed}</p>}
        <div className="approval-inbox-list">
          {waiting?.groups.map((group) => (
            <section key={group.conversation} aria-label={group.title}>
              <h3>{group.title}{group.auto_run && <small> · Auto-run is on here: most items are answered without a click</small>}</h3>
              <ul>
                {group.items.map((item) => {
                  const key = itemKey(group.conversation, item);
                  return (
                    <Row key={key} group={group} item={item} agents={agents} busy={busy.has(key)} error={errors[key]}
                      onDecide={(approved) => void decide(group, item, approved)} onShow={() => onShow(group.conversation, item.event)} />
                  );
                })}
              </ul>
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
