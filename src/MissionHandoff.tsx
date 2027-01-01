import { useEffect, useState } from "react";
import { api, type Conversation } from "./api";
import type { Mission } from "./mission.mjs";
import { handoffDraft, sameProjectChats } from "./mission-handoff.mjs";

export function MissionHandoff({ conversation, workspace, onFill }: {
  conversation: string; workspace: string;
  onFill: (source: string, mission: Mission) => void;
}) {
  const [open, setOpen] = useState(false);
  const [chats, setChats] = useState<Conversation[]>([]);
  const [source, setSource] = useState("");
  const [choices, setChoices] = useState<Mission[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!open) return;
    let active = true;
    setError("");
    api.list().then((list) => {
      if (!active) return;
      const local = sameProjectChats(list, conversation, workspace);
      setChats(local);
      if (!local.length) setError("Open a local conversation with this project.");
    }).catch((err) => { if (active) setError(String(err)); });
    return () => { active = false; };
  }, [open, conversation, workspace]);
  useEffect(() => {
    if (!source || !open) return;
    let active = true;
    api.missions(source, conversation).then((list) => {
      if (active) setChoices(list.filter((item) => handoffDraft(item)));
    }).catch((err) => { if (active) setError(String(err)); });
    return () => { active = false; };
  }, [source, conversation, open]);
  return <details className="mission-template" onToggle={(event) => {
    setOpen(event.currentTarget.open);
    if (!event.currentTarget.open) { setSource(""); setChoices(null); setChats([]); }
  }}>
    <summary>Continue a stopped or unfinished mission</summary>
    <p className="muted small">Choose a local chat in this project. Only the goal, conditions and a short evidence summary go into the draft. Review it before starting a new mission with the current chat’s permissions.</p>
    <label>Source conversation
      <select value={source} disabled={!chats.length} onChange={(event) => {
        setError(""); setChoices(null); setSource(event.target.value);
      }}>
        <option value="">Choose a chat…</option>
        {chats.map((c) => <option key={c.id} value={c.id}>{c.title}{c.id === conversation ? " (this chat)" : ""}</option>)}
      </select>
    </label>
    {error && <p role="alert" className="error-text">{error}</p>}
    {source && !choices && !error && <p role="status">Reading saved missions…</p>}
    {choices?.length === 0 && <p role="status">No unfinished checkpoints for this project in that chat.</p>}
    {choices?.map((mission) => {
      const draft = handoffDraft(mission);
      if (!draft) return null;
      return <div className="mission-card" key={mission.id}>
        <small>{new Date(mission.started).toLocaleString()} · {mission.state === "gaps" ? "Open requirements" : "Stopped"}</small>
        <p className="mission-goal">{mission.goal}</p>
        <ol className="mission-conditions plain">{mission.done_when.map((text, i) =>
          <li key={i}>{text}<small>{draft.evidence.includes(i + 1) ? "Had evidence · recheck" : "Needs evidence"}</small></li>)}</ol>
        <p className="muted small">{draft.summary}</p>
        {!draft.fits && <p className="muted small">The goal leaves no room for the summary. Only the goal and conditions will be copied.</p>}
        <button type="button" className="btn small-btn" onClick={() => onFill(source, mission)}>Draft continuation</button>
      </div>;
    })}
  </details>;
}
