import { useState } from "react";
import type { FeatureContext } from "../registry";
import { policies, type AutomationScope } from "./automation.mjs";

export function LiveControls({ ctx }: { ctx: FeatureContext }) {
  const [pending, setPending] = useState<AutomationScope | null>(null);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState("");
  const { conversation, facts, council, inApp } = ctx;
  const chat = facts.chatGrant == null ? null : { on: facts.chatGrant, full_capacity: facts.chatCapacity };
  const rows = policies(conversation, chat, council);
  const confirm = async (id: AutomationScope, title: string) => {
    if (!inApp || !conversation || saving || pending !== id) return;
    setSaving(true);
    try {
      await ctx.stopAutomation(id, conversation);
      setMessage(`${title} is off. Work already running can finish.`);
    } catch (error) {
      setMessage(`Could not confirm the change. ${String(error)}`);
    } finally {
      setPending(null);
      setSaving(false);
    }
  };
  return <details className="monitor-controls" onToggle={(event) => {
    if (!event.currentTarget.open && !saving) setPending(null);
  }}>
    <summary>Automation controls</summary>
    <p>Turn off automatic actions without interrupting work already running. Each setting is independent.</p>
    {!inApp ? <p>Preview only. Changes are available in the desktop app.</p> : !conversation && <p>Open a chat to change these settings.</p>}
    {rows.map(({ id, title, on, note }) => <div key={id}>
      <strong>{title}</strong>
      <span>{on == null ? "Unknown" : on ? "On" : "Off"}</span>
      <small>{note}{id === "chat" && council?.auto_run_commands && " The computer-wide command setting stays on."}</small>
      {inApp && conversation && on && (pending === id
        ? <><button type="button" className="btn small" disabled={saving} onClick={() => void confirm(id, title)}>
          {saving ? "Saving…" : id === "chat" ? "Confirm for this chat" : "Confirm for this computer"}
        </button><button type="button" className="btn small ghost" disabled={saving} onClick={() => setPending(null)}>Cancel</button></>
        : <button type="button" className="btn small ghost" disabled={saving} aria-label={`Turn off ${title}`}
          onClick={() => { setPending(id); setMessage(""); }}>Turn off</button>)}
    </div>)}
    <span role="status">{message}</span>
  </details>;
}
