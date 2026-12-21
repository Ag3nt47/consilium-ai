import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type Scope = "global" | "project" | "agent";
interface Entry {
  id: string; scope: Scope; scope_key: string; text: string; author_agent: string;
  confidence: number; source_ref: string; timestamp: number; supersedes_id: string | null;
  pinned: boolean; active: boolean;
}
interface Audit { action: string; author: string; timestamp: number }

export function MemoryInspector({ conversation, agents }: {
  conversation: string | null; agents: { id: string; name: string }[];
}) {
  const [scope, setScope] = useState<Scope>("global");
  const [specialists, setSpecialists] = useState<{ id: string; name: string }[]>([]);
  const [agent, setAgent] = useState("");
  const [query, setQuery] = useState("");
  const [history, setHistory] = useState(false);
  const [entries, setEntries] = useState<Entry[]>([]);
  const [audit, setAudit] = useState<{ id: string; rows: Audit[] } | null>(null);
  const [editing, setEditing] = useState<Entry | null>(null);
  const [text, setText] = useState("");
  const [source, setSource] = useState("");
  const [confidence, setConfidence] = useState(1);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const owners = [...agents, ...specialists];
  const owner = agent || owners[0]?.id || null;
  const args = { conversation, agent: owner };

  useEffect(() => {
    if (scope !== "agent") return;
    let active = true;
    void invoke<{ specialists: { id: string; blueprint: { role: string } }[] }>("roster_list")
      .then(result => { if (active) setSpecialists(result.specialists.map(item => ({ id: item.id, name: `${item.blueprint.role} (${item.id.slice(0, 8)})` }))); })
      .catch(() => { if (active) setSpecialists([]); });
    return () => { active = false; };
  }, [scope]);

  async function refresh() {
    setNotice("");
    try { setEntries(await invoke<Entry[]>("memory_search", { ...args, scope, query, history })); }
    catch (error) { setEntries([]); setNotice(String(error)); }
  }

  useEffect(() => {
    let cancelled = false;
    setEntries([]);
    setAudit(null);
    setEditing(null);
    setText("");
    setSource("");
    setConfidence(1);
    setNotice("");
    void invoke<Entry[]>("memory_search", { conversation, agent: owner, scope, query: "", history })
      .then((result) => { if (!cancelled) setEntries(result); })
      .catch((error) => { if (!cancelled) setNotice(String(error)); });
    return () => { cancelled = true; };
  }, [conversation, owner, scope, history]);

  async function action(operation: () => Promise<unknown>) {
    setBusy(true);
    try { await operation(); await refresh(); }
    catch (error) { setNotice(String(error)); }
    finally { setBusy(false); }
  }

  function clearDraft() { setEditing(null); setText(""); setSource(""); setConfidence(1); }

  return <div className="memory-inspector">
    <h4>Memory Inspector</h4>
    <p className="muted small">Search evidence-backed facts, inspect the author and confidence, and review superseded entries. Agent scratchpads are scoped to their owner.</p>
    <div className="row" style={{ flexWrap: "wrap" }}>
      <label className="field">Scope <select value={scope} onChange={e => setScope(e.target.value as Scope)}>
        <option value="global">Global</option><option value="project">Current project</option><option value="agent">Agent scratchpad</option>
      </select></label>
      {scope === "agent" && <label className="field">Agent <select value={owner ?? ""} onChange={e => setAgent(e.target.value)}>
        {owners.map(item => <option value={item.id} key={item.id}>{item.name}</option>)}
      </select></label>}
      <label className="toggle"><input type="checkbox" checked={history} onChange={e => setHistory(e.target.checked)} /> Show superseded</label>
    </div>
    <form className="row" onSubmit={e => { e.preventDefault(); void refresh(); }}>
      <input aria-label="Search memories" value={query} onChange={e => setQuery(e.target.value)} placeholder="Search memory" />
      <button className="btn" disabled={busy}>Search</button>
    </form>
    <div style={{ maxHeight: "26rem", overflowY: "auto" }}>
      {entries.length === 0 && <p className="muted small">No matching entries.</p>}
      {entries.map(entry => <div key={entry.id} className="setting-card" style={{ padding: "0.6rem 0", borderBottom: "1px solid var(--line, #555)" }}>
        <p style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{entry.text}</p>
        <p className="muted small">{entry.author_agent} · {new Date(entry.timestamp).toLocaleString()} · {Math.round(entry.confidence * 100)}% confidence · {entry.active ? "Active" : "Superseded"}{entry.pinned ? " · Pinned" : ""}</p>
        <p className="muted small" style={{ overflowWrap: "anywhere" }}>Source: {entry.source_ref}{entry.supersedes_id ? ` · Replaces ${entry.supersedes_id}` : ""}</p>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <button className="btn ghost small-btn" disabled={busy || !entry.active} onClick={() => { setEditing(entry); setText(entry.text); setSource(entry.source_ref); setConfidence(entry.confidence); }}>Edit</button>
          <button className="btn ghost small-btn" disabled={busy} onClick={() => void action(() => invoke("memory_pin", { ...args, id: entry.id, pinned: !entry.pinned }))}>{entry.pinned ? "Unpin" : "Pin"}</button>
          <button className="btn ghost small-btn" disabled={busy} onClick={() => { if (audit?.id === entry.id) setAudit(null); else void action(async () => setAudit({ id: entry.id, rows: await invoke<Audit[]>("memory_audit", { ...args, id: entry.id }) })); }}>Audit</button>
          {entry.scope === "agent" && entry.active && <>
            <button className="btn ghost small-btn" disabled={busy} onClick={() => void action(() => invoke("memory_promote", { ...args, id: entry.id, scope: "global" }))}>Promote to global</button>
            <button className="btn ghost small-btn" disabled={busy} onClick={() => void action(() => invoke("memory_promote", { ...args, id: entry.id, scope: "project" }))}>Promote to project</button>
          </>}
          <button className="btn ghost small-btn" disabled={busy} onClick={() => { if (window.confirm("Permanently forget this memory?")) void action(() => invoke("memory_forget", { ...args, id: entry.id })); }}>Forget</button>
        </div>
        {audit?.id === entry.id && <ul className="muted small">{audit.rows.map((row, i) => <li key={i}>{row.action} · {row.author} · {new Date(row.timestamp).toLocaleString()}</li>)}</ul>}
      </div>)}
    </div>
    <form onSubmit={e => { e.preventDefault(); void action(async () => {
      await invoke("memory_write", { ...args, draft: { scope, text, source_ref: source, confidence, pinned: editing?.pinned ?? false }, supersedesId: editing?.id ?? null });
      clearDraft();
    }); }}>
      <div className="section-label">{editing ? "Correct memory" : "Add memory"}</div>
      <textarea className="memory-editor" aria-label="Memory text" rows={3} value={text} onChange={e => setText(e.target.value)} required maxLength={8000} />
      <label className="field">Source <input required maxLength={500} value={source} onChange={e => setSource(e.target.value)} placeholder="Evidence or reference" /></label>
      <label className="field">Confidence <input type="number" min={0} max={1} step={0.05} value={confidence} onChange={e => setConfidence(Number(e.target.value))} /></label>
      <div className="row"><button className="btn" disabled={busy || !text.trim() || !source.trim()}>{editing ? "Save correction" : "Save fact"}</button>{editing && <button type="button" className="btn ghost" onClick={clearDraft}>Cancel</button>}</div>
    </form>
    {notice && <p role="status" className="muted small">{notice}</p>}
  </div>;
}
