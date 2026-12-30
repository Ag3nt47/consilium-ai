import { useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState } from "../kit";
import type { PanelProps } from "../registry";
import { changeOnboarding, onboardingRows, startOnboarding, type Row } from "./api";

const TITLES: Record<string, string> = { instructions: "Keeps to instructions", commands: "Writes commands", long: "Holds a long text" };

export function OnboardingPanel({ onClose }: PanelProps) {
  const { on } = useCapability("ai_onboarding");
  const { data, error, refresh } = useEngine(() => onboardingRows(), "ai_onboarding/changed", []);
  const rows = [...(data ?? [])].sort((a, b) => Number(b.waiting) - Number(a.waiting));
  return (
    <Dialog title="Get to know a new AI" note="Questions a program can check. What an AI says about itself is not asked." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="ai_onboarding" />
      {error && <p className="kit-error" role="alert">The council could not be read: {error}</p>}
      {data && !rows.length && <EmptyState title="The council is empty.">Add an AI in Settings first.</EmptyState>}
      {rows.map((row) => <AiCard key={row.id} row={row} on={on} refresh={refresh} />)}
    </Dialog>
  );
}

function AiCard({ row, on, refresh }: { row: Row; on: boolean; refresh: () => Promise<void> }) {
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState("");
  const act = async (work: () => Promise<unknown>) => {
    setError("");
    try { await work(); } catch (reason) { setError(sentence(reason)); }
    await refresh();
  };
  const { profile } = row;
  return <article className="fields-card" aria-label={row.name}>
    <h5>{row.name} {row.local && <Badge>On this computer</Badge>} {row.asking ? <Badge tone="busy">Being asked</Badge> : row.waiting ? <Badge tone="warn">New</Badge> : null} {row.changed && <Badge tone="warn">Uses another model now</Badge>}</h5>
    {profile ? <>
      <ul className="fields-list">{profile.checks.map((check, at) => <li key={at}><Badge tone={check.ok ? "good" : "bad"}>{check.ok ? "Yes" : "No"}</Badge> <strong>{TITLES[check.id] ?? check.id}</strong> {check.detail} <span className="kit-note">{(check.ms / 1000).toFixed(1)} s</span></li>)}</ul>
      {profile.stopped && <p className="kit-error" role="alert">It could not be asked to the end: {profile.stopped}</p>}
      {row.changed && <p className="kit-note">These results are about the model it used then. It is given no reminders and no briefing until you ask it again.</p>}
      <p className="kit-note">Asked {dateAndTime(profile.at)}{profile.model && ` with ${profile.model}`}. {profile.checks.some((check, at) => !check.ok && !profile.checks.slice(at + 1).some((later) => later.id === check.id)) ? "It is reminded of what it missed in every chat. " : ""}{profile.holds >= 3_000 ? `Its briefing is at most ${num(Math.min(row.local ? 560 : 2_000, Math.floor(profile.holds / 10)))} characters.` : "It holds too little for a briefing."}</p>
      <label className="fields-check"><input type="checkbox" checked={profile.briefing} disabled={!on} onChange={(event) => void act(() => changeOnboarding({ agent: row.id, act: "briefing", on: event.target.checked }))} /> Brief it for its first three answers in a chat</label>
    </> : <p>{row.waiting ? "It joined and was not asked anything yet." : "It was never asked."}</p>}
    {row.hindered && <p className="kit-note">{row.hindered}</p>}
    {error && <p className="kit-error" role="alert">{error}</p>}
    {asking ? <ApprovalRow title={`Ask ${row.name} up to four short questions?`} why={row.local ? "It runs on this computer and costs nothing but time." : "They count against its allowance like messages. The longest has about 24,000 characters. It sees no files and nothing of your chats."} approve="Ask it" deny="Not now"
      onOnce={async () => { setAsking(false); await act(() => startOnboarding({ agent: row.id })); }} onDeny={() => setAsking(false)} />
      : <div className="kit-row">
        <button type="button" className="btn" disabled={!on || !!row.hindered || row.asking} onClick={() => setAsking(true)}>{profile ? "Ask again…" : "Ask it…"}</button>
        {row.waiting && <button type="button" className="btn ghost" onClick={() => void act(() => changeOnboarding({ agent: row.id, act: "skip" }))}>Leave it as it is</button>}
        {profile && <button type="button" className="btn ghost" onClick={() => void act(() => changeOnboarding({ agent: row.id, act: "forget" }))}>Forget the results</button>}
      </div>}
  </article>;
}
