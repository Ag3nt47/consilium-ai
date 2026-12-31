import { badge } from "./approval-inbox.mjs";
import "./approval-inbox.css";

export function ApprovalInboxButton({ total, onOpen }: { total: number; onOpen: () => void }) {
  if (!total) return null;
  return (
    <button type="button" className="btn wide approval-inbox-open" onClick={onOpen}
      title="Requests, commands and tool calls waiting for you, in every conversation">
      Waiting for you <span className="approval-inbox-badge">{badge(total)}</span>
    </button>
  );
}
