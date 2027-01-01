import { useState } from "react";
import choices from "../../../src-tauri/src/ai_onboarding_choices.json";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState } from "../kit";
import type { PanelProps } from "../registry";
import { changeOnboarding, onboardingRows, startOnboarding, type Row } from "./api";
import { vaultView, type Skill } from "../skill-vault/api";
import { availableSkills, currentChoices, skillChange } from "./skill-choice.mjs";
import { ProjectBriefing } from "./ProjectBriefing";

const TITLES: Record<string, string> = { instructions: "Keeps to instructions", commands: "Writes commands", long: "Holds a long text" };

export function OnboardingPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("ai_onboarding");
  const { data, error, refresh } = useEngine(() => onboardingRows(), "ai_onboarding/changed", []);
  const rows = [...(data ?? [])].sort((a, b) => Number(b.waiting) - Number(a.waiting));
  return (
    <Dialog title="Get to know a new AI" note="Questions a program can check. What an AI says about itself is not asked." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="ai_onboarding" />
      <p className="kit-note">Choose each AI’s automatic instructions below. Turn on Skill vault in Settings → Tools to edit these choices.</p>
      {error && <p className="kit-error" role="alert">The council could not be read: {error}</p>}
      {data && !rows.length && <EmptyState title="The council is empty.">Add an AI in Settings first.</EmptyState>}
      {rows.map((row) => <AiCard key={row.id} row={row} on={on} ctx={ctx} refresh={refresh} />)}
    </Dialog>
  );
}

function AiCard({ row, on, ctx, refresh }: { row: Row; on: boolean; ctx: PanelProps["ctx"]; refresh: () => Promise<void> }) {
  const [asking, setAsking] = useState(false);
  const { on: vaultOn } = useCapability("skill_vault");
  const [editing, setEditing] = useState(false);
  const [saved, setSaved] = useState(false);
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
      <ProjectBriefing key={JSON.stringify([profile.at, ctx.conversation, ctx.workspace, ctx.council?.project_memory, row.changed, on, profile.briefing])}
        profile={profile} name={row.name} conversation={ctx.conversation} refresh={refresh}
        enabled={on && !row.changed && !row.asking && (!ctx.inApp || !!ctx.council?.project_memory)} />
      {!row.changed && !profile.stopped && (
        <details>
          <summary>Preferred skills and tools ({profile.preferred.length} of 2)</summary>
          <p className="kit-note">Choose up to two suggestions for this model’s chat instructions. Read-only tools appear only with project access. No permissions change and nothing runs automatically.</p>
          {choices.map(({ id, title, hint }) => {
            const checked = profile.preferred.includes(id);
            return <label key={id} className="fields-check">
              <input type="checkbox" checked={checked} disabled={!on || row.asking || (!checked && profile.preferred.length >= 2)}
                onChange={(event) => {
                  const enabled = event.target.checked;
                  void act(() => changeOnboarding({ agent: row.id, act: "prefer", choice: id, at: profile.at, on: enabled }));
                }} />
              <span><strong>{title}</strong> <span className="kit-note">{id.endsWith(".md") ? "Skill" : "Tool"} · {id}</span><br />{hint}</span>
            </label>;
          })}
        </details>
      )}
    </> : <p>{row.waiting ? "It joined and was not asked anything yet." : "It was never asked."}</p>}
    {row.hindered && <p className="kit-note">{row.hindered}</p>}
    {row.skill_error ? <p className="kit-error" role="alert">No vault instructions will be used. {row.skill_error}</p>
      : row.skills !== undefined && <>
        <div className="kit-row">
          <button type="button" className="btn ghost" disabled={!vaultOn} aria-expanded={vaultOn && editing}
            onClick={() => { setEditing(!editing); setSaved(false); }}>Vault skills and tool instructions</button>
          <span className="kit-note" role="status">{saved && "Saved. "}{row.skills === null ? "All active vault skills" :
            Object.keys(row.skills).length ? "Selected vault skills only" : "No automatic vault skills"}</span>
        </div>
        {vaultOn && editing && <SkillPicker key={JSON.stringify(row.skills)} row={row}
          done={() => { setEditing(false); setSaved(true); void refresh(); }} />}
      </>}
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

function SkillPicker({ row, done }: { row: Row; done: () => void }) {
  const { data, error } = useEngine(() => vaultView(), "skill_vault/changed", []);
  if (error) return <p className="kit-error" role="alert">{error}</p>;
  if (!data) return <p className="kit-note">Reading the vault…</p>;
  const skills = availableSkills(data.skills);
  return <SkillForm key={JSON.stringify(skills.map(s => [s.id, s.instance, s.version]))} row={row} skills={skills} done={done} />;
}

function SkillForm({ row, skills, done }: { row: Row; skills: Skill[]; done: () => void }) {
  const selected = currentChoices(skills, row.skills);
  const [restricted, setRestricted] = useState(row.skills !== null);
  const [chosen, setChosen] = useState(() => selected.map(skill => skill.id));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async () => {
    setBusy(true);
    try {
      await changeOnboarding(skillChange(row.id, restricted, skills.filter(skill => chosen.includes(skill.id))));
      done();
    } catch (reason) {
      setError(sentence(reason));
      setBusy(false);
    }
  };
  return <fieldset className="fields" disabled={busy}>
    <legend>Automatic instructions for {row.name}</legend>
    <p className="kit-note">These choices apply across chats. They never grant file access or permission to run a tool. Hand over still requires separate approval.</p>
    <label className="fields-check"><input type="checkbox" checked={restricted} onChange={e => setRestricted(e.target.checked)} />Use only the skills I select</label>
    {restricted ? <>
      {selected.length < Object.keys(row.skills ?? {}).length && <p className="kit-note">Some saved skills are unavailable. Saving removes those selections.</p>}
      {!skills.length && <p className="kit-note">The vault has no available skills.</p>}
      <div className="fields-checks">{skills.map(skill => <label key={skill.id} className="fields-check">
        <input type="checkbox" checked={chosen.includes(skill.id)} onChange={e => {
          const checked = e.target.checked;
          setChosen(now => checked ? [...now, skill.id] : now.filter(id => id !== skill.id));
        }} />
        <span><strong>{skill.title}</strong> <Badge>{skill.id}</Badge> {skill.origin === "wrapper" && <Badge>Tool wrapper</Badge>} {skill.summary}</span>
      </label>)}</div>
      {!chosen.length && <p className="kit-note">Saving an empty selection keeps all automatic vault instructions out of this AI’s prompts.</p>}
    </> : <p className="kit-note">All active vault skills can match, including ones added later.</p>}
    {error && <p className="kit-error" role="alert">{error}</p>}
    <div className="kit-row"><button type="button" className="btn primary" onClick={() => void save()}>Save skill choices</button></div>
  </fieldset>;
}
