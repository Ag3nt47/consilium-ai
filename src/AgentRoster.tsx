import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { IN_APP, type AgentInfo } from "./api";
import "./agent-roster.css";

type Tier = "fast" | "balanced" | "frontier";
type Scope = "global" | "project" | "agent";
type Status = "active" | "idle" | "archived";

interface Blueprint {
  role: string;
  model_tier: Tier;
  system_prompt: string;
  tool_allowlist: ("read" | "edit")[];
  voice_id: string;
  stereo_pan: number;
  memory_scopes: Scope[];
}

interface Specialist {
  id: string;
  blueprint: Blueprint;
  provider: string;
  workspace: string;
  conversation: string;
  status: Status;
  promoted: boolean;
  task: string;
  summary: string;
  last_error: string | null;
  worktree: string | null;
  updated_at: number;
  turn_count: number;
  phase: string;
  cancel_requested: boolean;
}

interface Limits {
  max_concurrency: number;
  ttl_seconds: number;
  idle_ttl_hours: number;
}

interface Roster {
  limits: Limits;
  blueprints: Blueprint[];
  specialists: Specialist[];
}

type Mode = { kind: "spawn" } | { kind: "wake" | "edit"; specialist: Specialist };

const GROUPS: [Status, string][] = [["active", "Active"], ["idle", "Idle / Reusable"], ["archived", "Archived"]];

function PersonaFields({ value, onChange }: { value: Blueprint; onChange: (blueprint: Blueprint) => void }) {
  const set = <K extends keyof Blueprint>(key: K, field: Blueprint[K]) => onChange({ ...value, [key]: field });
  return <div className="roster-persona-fields">
    <label>Role<input value={value.role} maxLength={80} required onChange={event => set("role", event.target.value)} /></label>
    <label>Model tier<select value={value.model_tier} onChange={event => set("model_tier", event.target.value as Tier)}>
      <option value="fast">Fast · prefer local</option><option value="balanced">Balanced</option><option value="frontier">Frontier · prefer cloud</option>
    </select></label>
    <label className="roster-wide">Instructions<textarea rows={4} value={value.system_prompt} onChange={event => set("system_prompt", event.target.value)} required maxLength={12000} /></label>
    <label>Tool access<select value={value.tool_allowlist.includes("edit") ? "edit" : value.tool_allowlist.includes("read") ? "read" : "chat"} onChange={event => set("tool_allowlist", event.target.value === "edit" ? ["read", "edit"] : event.target.value === "read" ? ["read"] : [])}>
      <option value="chat">Chat only</option><option value="read">Read project</option><option value="edit">Read / edit isolated copy</option>
    </select></label>
    <label>Voice profile ID<input value={value.voice_id} onChange={event => set("voice_id", event.target.value)} placeholder="Default voice" maxLength={200} /></label>
    <label>Stereo pan ({value.stereo_pan.toFixed(2)})<input type="range" min={-1} max={1} step={0.05} value={value.stereo_pan} onChange={event => set("stereo_pan", Number(event.target.value))} /></label>
    <fieldset className="roster-scopes"><legend>Memory scopes</legend>
      {(["global", "project", "agent"] as Scope[]).map(scope => <label className="toggle" key={scope}>
        <input type="checkbox" checked={value.memory_scopes.includes(scope)} onChange={event => set("memory_scopes", event.target.checked ? [...value.memory_scopes, scope] : value.memory_scopes.filter(s => s !== scope))} /> {scope}
      </label>)}
    </fieldset>
  </div>;
}

export default function AgentRoster({ conversation, workspace, agents, close }: {
  conversation: string | null; workspace: string | null; agents: AgentInfo[]; close: () => void;
}) {
  const [roster, setRoster] = useState<Roster | null>(null);
  const [limits, setLimits] = useState<Limits | null>(null);
  const [persona, setPersona] = useState<Blueprint | null>(null);
  const [mode, setMode] = useState<Mode>({ kind: "spawn" });
  const [task, setTask] = useState("");
  const [provider, setProvider] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function refresh() {
    const result = await invoke<Roster>("roster_list");
    setRoster(result);
    setLimits(value => value ?? result.limits);
    setPersona(value => value ?? result.blueprints[0]);
    setLoadError(null);
  }

  useEffect(() => {
    if (!IN_APP) return;
    let live = true;
    let pending = false;
    async function poll() {
      if (pending) return;
      pending = true;
      try {
        const result = await invoke<Roster>("roster_list");
        if (!live) return;
        setRoster(result);
        setLimits(value => value ?? result.limits);
        setPersona(value => value ?? result.blueprints[0]);
        setLoadError(null);
      } catch (error) { if (live) setLoadError(String(error)); }
      finally { pending = false; }
    }
    void poll();
    const timer = window.setInterval(() => void poll(), 1200);
    return () => { live = false; window.clearInterval(timer); };
  }, []);

  function resetForm() {
    setMode({ kind: "spawn" });
    setTask("");
    setPersona(roster?.blueprints[0] ?? null);
  }

  async function action(command: string, args: Record<string, unknown>, success: string) {
    setBusy(true); setError(null); setNotice(null);
    try {
      await invoke(command, args);
      setNotice(success);
      await refresh();
      return true;
    } catch (error) { setError(String(error)); return false; }
    finally { setBusy(false); }
  }

  async function submit() {
    if (!persona) return;
    if (mode.kind === "edit") {
      if (await action("roster_edit", { id: mode.specialist.id, blueprint: persona }, "Persona saved.")) resetForm();
    } else if (conversation) {
      if (mode.kind === "wake") {
        if (await action("roster_wake", { id: mode.specialist.id, conversation, task }, "Specialist resumed.")) resetForm();
      } else if (await action("roster_spawn", { conversation, blueprint: persona, provider: provider || null, task }, "Specialist scheduled. A matching idle persona will be reused if found.")) resetForm();
    }
  }

  function openForm(kind: "wake" | "edit", specialist: Specialist) {
    setMode({ kind, specialist });
    setPersona(specialist.blueprint);
    setTask(""); setError(null); setNotice(null);
  }

  const available = agents.filter(agent => agent.member && agent.available && agent.signed_in !== false && agent.local_power !== "off");
  const active = roster?.specialists.filter(agent => agent.status === "active").length ?? 0;

  return <div className="modal-backdrop" onClick={close}>
    <div className="modal roster-modal" role="dialog" aria-modal="true" aria-labelledby="roster-title" onClick={event => event.stopPropagation()} onKeyDown={event => { if (event.key === "Escape") close(); }}>
      <div className="modules-heading"><div><h2 id="roster-title">Agent Roster</h2><p className="muted small">Specialists run in separate git worktrees, then hibernate with their result ready for another task.</p></div><button className="btn ghost" onClick={close} aria-label="Close Agent Roster">Close</button></div>
      {!IN_APP && <p className="muted">Open Consilium desktop to run specialists.</p>}
      {loadError && <p className="error" role="alert">{loadError}</p>}
      {error && <p className="error" role="alert">{error}</p>}
      {notice && <p className="muted" role="status">{notice}</p>}
      {roster && limits && <>
        <form className="module-card roster-form" onSubmit={event => { event.preventDefault(); void submit(); }}>
          <h3>{mode.kind === "edit" ? `Edit ${mode.specialist.blueprint.role}` : mode.kind === "wake" ? `Wake ${mode.specialist.blueprint.role}` : "Spawn or reuse a specialist"}</h3>
          {mode.kind === "spawn" && <div className="roster-controls">
            <label>Blueprint<select value={roster.blueprints.some(template => template.role === persona?.role) ? persona?.role : ""} onChange={event => setPersona(roster.blueprints.find(template => template.role === event.target.value) ?? persona)}>
              {!roster.blueprints.some(template => template.role === persona?.role) && <option value="">Custom persona</option>}
              {roster.blueprints.map(template => <option key={template.role}>{template.role}</option>)}
            </select></label>
            <label>Provider<select value={provider} onChange={event => setProvider(event.target.value)}><option value="">Auto (model tier)</option>
              {available.map(agent => <option key={agent.id} value={agent.id}>{agent.name}</option>)}
            </select></label>
          </div>}
          {persona && mode.kind !== "wake" && <details open={mode.kind === "edit" || undefined}><summary>Persona · tools, voice and memory</summary><PersonaFields value={persona} onChange={setPersona} /></details>}
          {mode.kind !== "edit" && <>
            {!conversation || !workspace ? <p className="muted small">Open a conversation with a git project folder first.</p> : <p className="muted small roster-path" title={workspace}>Project {workspace}</p>}
            <label>Task<textarea required rows={3} maxLength={24000} value={task} onChange={event => setTask(event.target.value)} placeholder="Describe a focused task for this specialist…" /></label>
            <p className="muted small">The provider's existing Council permissions cap tool access. Reports appear in this conversation.</p>
          </>}
          <div className="module-card-controls">
            <button className="btn primary" type="submit" disabled={busy || !persona || (mode.kind !== "edit" && (!conversation || !workspace || !task.trim() || active >= roster.limits.max_concurrency))}>{mode.kind === "edit" ? "Save persona" : mode.kind === "wake" ? "Wake" : "Run specialist"}</button>
            {mode.kind !== "spawn" && <button className="btn ghost" type="button" onClick={resetForm}>Cancel</button>}
            <span className="muted small">{active} / {roster.limits.max_concurrency} active</span>
          </div>
        </form>
        {GROUPS.map(([status, label]) => {
          const group = roster.specialists.filter(s => s.status === status).sort((a, b) => b.updated_at - a.updated_at);
          return <section className="roster-group" key={status}><h3>{label} <span className="muted small">{group.length}</span></h3>
            {!group.length && <p className="muted small">No specialists in this group.</p>}
            {group.map(specialist => <article className="module-card roster-card" key={specialist.id}>
              <header><div><h3>{specialist.blueprint.role}{specialist.promoted && <span className="roster-promoted"> · Promoted</span>}</h3><small className="muted">{agents.find(agent => agent.id === specialist.provider)?.name ?? specialist.provider} · {specialist.blueprint.model_tier} · {specialist.turn_count} {specialist.turn_count === 1 ? "task" : "tasks"}</small></div><span className={`roster-status ${status}`}>{specialist.phase}</span></header>
              <p className="small roster-path" title={specialist.worktree ?? specialist.workspace}>{specialist.worktree ?? specialist.workspace}</p>
              {specialist.task && <p className="small roster-task">{specialist.task}</p>}
              {specialist.last_error && <p className="error small">{specialist.last_error}</p>}
              {specialist.summary && <details><summary>Previous result</summary><pre className="roster-result">{specialist.summary}</pre></details>}
              <div className="module-card-controls">
                {status === "idle" && <button className="btn small-btn primary" disabled={busy || !workspace} onClick={() => openForm("wake", specialist)}>Wake</button>}
                <button className="btn small-btn" disabled={busy} onClick={() => void action("roster_clone", { id: specialist.id }, "Persona cloned. Its new branch will be created when woken.")}>Clone</button>
                {status !== "active" && <button className="btn small-btn" disabled={busy} onClick={() => openForm("edit", specialist)}>Edit Persona</button>}
                {status === "idle" && <button className="btn small-btn" disabled={busy} onClick={() => void action("roster_promote", { id: specialist.id }, specialist.promoted ? "Specialist will follow the idle limit again." : "Promoted to a retained reusable specialist.")}>{specialist.promoted ? "Demote" : "Promote"}</button>}
                {status !== "archived" && <button className="btn ghost small-btn" disabled={busy || specialist.cancel_requested} onClick={() => void action("roster_terminate", { id: specialist.id }, "Specialist will be archived. Its worktree is retained for review.")}>Terminate</button>}
              </div>
            </article>)}
          </section>;
        })}
        <form className="module-card roster-form" onSubmit={event => { event.preventDefault(); void action("roster_configure", { limits }, "Pool limits saved for subsequent requests."); }}>
          <h3>Pool limits</h3>
          <div className="roster-controls">
            <label>Concurrent specialists<input type="number" min={1} max={8} value={limits.max_concurrency} required onChange={event => setLimits({ ...limits, max_concurrency: Number(event.target.value) })} /></label>
            <label>Task time limit (seconds)<input type="number" min={30} max={3600} value={limits.ttl_seconds} required onChange={event => setLimits({ ...limits, ttl_seconds: Number(event.target.value) })} /></label>
            <label>Idle retention (hours)<input type="number" min={1} max={720} value={limits.idle_ttl_hours} required onChange={event => setLimits({ ...limits, idle_ttl_hours: Number(event.target.value) })} /></label>
          </div>
          <p className="muted small">Promoted specialists remain reusable after the idle retention limit. Existing requests keep their original task limit.</p>
          <button className="btn small-btn" type="submit" disabled={busy}>Save limits</button>
        </form>
      </>}
    </div>
  </div>;
}
