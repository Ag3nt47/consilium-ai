import { useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { Badge, CapabilitySwitch, Dialog, EmptyState, Section } from "../kit";
import type { PanelProps } from "../registry";
import { askStep, shedView, type Blueprint, type Draft, type Kept, type Step } from "./api";

const EMPTY: Draft = { role: "", purpose: "", instructions: "", tier: "balanced", tools: ["read"], memory: ["project"] };
const TIERS: Record<string, string> = { fast: "Fast, on this computer if it can", balanced: "Balanced", frontier: "The most capable" };
const files = (tools: string[]) => (tools.includes("edit") ? "Changes files in its own worktree" : tools.includes("read") ? "Reads files" : "Sees no files");
const draftOf = (print: Blueprint, purpose: string): Draft => ({ role: print.role, purpose, instructions: print.system_prompt, tier: print.model_tier, tools: print.tool_allowlist, memory: print.memory_scopes });

export function AgentShedPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("agent_shed");
  const { data, error } = useEngine(() => shedView(), "agent_shed/changed", []);
  const [editing, setEditing] = useState<{ step: "create" | "update"; draft: Draft } | null>(null);
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const [job, setJob] = useState("");
  const [busy, setBusy] = useState(false);
  const able = on && !busy && !!ctx.conversation;
  const ask = async (step: Step, role: string, draft: Draft | null = null) => {
    if (!ctx.conversation) return;
    setBusy(true);
    setSaid(null);
    try {
      await askStep({ conversation: ctx.conversation, step, role, draft });
      setEditing(null);
      setSaid({ wrong: false, text: "A card waits in the chat. It is done when you approve it there." });
    } catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Agent Shed" note="Specialised agents the council can give work to, beside the built-in ones. Each works in its own worktree, within the access of the AI that plays it." size="wide" onClose={onClose}
      footer={<><button type="button" className="btn ghost" onClick={() => { onClose(); ctx.run("agent-roster"); }}>Agents at work</button><button type="button" className="btn primary" onClick={onClose}>Done</button></>}>
      <CapabilitySwitch id="agent_shed" />
      {error && <p className="kit-error" role="alert">The shed could not be read: {error}</p>}
      {!ctx.conversation && <p className="kit-note">Open a conversation to change the shed: each change is asked about in the chat.</p>}
      {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
      {editing ? <Editor key={editing.step + editing.draft.role} {...editing} busy={!able} builtIn={data?.built_in ?? []} onAsk={(draft) => void ask(editing.step, editing.step === "create" ? "" : draft.role, draft)} onLeave={() => setEditing(null)} /> : <>
        <Section title="A new agent" note="Write it yourself, or let the council draft one. A draft comes back as a card for you to approve.">
          <div className="fields"><div className="fields-row">
            <label>What it should be good at<input value={job} maxLength={300} placeholder="Reading long build logs" onChange={(event) => setJob(event.target.value)} /></label>
            <button type="button" className="btn" disabled={!able || !job.trim()} onClick={() => { ctx.offerDraft(`Propose one specialised agent for my Agent Shed. What it should be good at: ${job.trim()}\nGive it the least access that does the job, and instructions that say how it checks its own work.`); onClose(); }}>Draft it in the chat</button>
            <button type="button" className="btn ghost" onClick={() => setEditing({ step: "create", draft: EMPTY })}>Write it myself</button>
          </div></div>
        </Section>
        {data && !data.agents.length && <EmptyState title="The shed is empty.">The built-in specialists work without it.</EmptyState>}
        {data?.agents.map((kept) => <AgentCard key={kept.versions[kept.versions.length - 1].blueprint.role} kept={kept} able={able} ask={ask} edit={(draft) => setEditing({ step: "update", draft })} />)}
        {!!data?.purged.length && <Section title="Purged" note="Only the name and the time are kept."><ul className="fields-list">{data.purged.map((gone) => <li key={gone.role + gone.at}>{gone.role}, {num(gone.versions)} {gone.versions === 1 ? "version" : "versions"}, {dateAndTime(gone.at)}</li>)}</ul></Section>}
      </>}
    </Dialog>
  );
}

function AgentCard({ kept, able, ask, edit }: { kept: Kept; able: boolean; ask: (step: Step, role: string) => Promise<void>; edit: (draft: Draft) => void }) {
  const [open, setOpen] = useState(false);
  const now = kept.versions[kept.versions.length - 1], print = now.blueprint;
  const [shown, setShown] = useState(now.version);
  const version = kept.versions.find((item) => item.version === shown) ?? now;
  return <article className="fields-card" aria-label={print.role}>
    <h5>{print.role} <Badge>Version {now.version}</Badge> <Badge tone={kept.retired ? "off" : "good"}>{kept.retired ? "Retired" : "In use"}</Badge> <Badge tone={print.tool_allowlist.includes("edit") ? "warn" : "plain"}>{files(print.tool_allowlist)}</Badge></h5>
    <p>{kept.purpose}</p>
    <p className="kit-note">{TIERS[print.model_tier]}. Memory: {print.memory_scopes.join(", ") || "none"}. {kept.origin === "you" ? "Made by you" : `Proposed by ${kept.origin}`}, changed {dateAndTime(now.at)}.</p>
    <div className="kit-row">
      <button type="button" className="btn ghost" aria-expanded={open} onClick={() => setOpen((is) => !is)}>{open ? "Close" : "Read"}</button>
      <button type="button" className="btn ghost" disabled={!able} onClick={() => edit(draftOf(print, kept.purpose))}>Change…</button>
      <button type="button" className="btn ghost" disabled={!able} onClick={() => void ask(kept.retired ? "restore" : "retire", print.role)}>{kept.retired ? "Bring back…" : "Retire…"}</button>
      <button type="button" className="btn ghost" disabled={!able} onClick={() => void ask("purge", print.role)}>Purge…</button>
    </div>
    {open && <div className="fields">
      {kept.versions.length > 1 && <div className="fields-row"><label>Version<select value={shown} onChange={(event) => setShown(Number(event.target.value))}>{kept.versions.map((item) => <option key={item.version} value={item.version}>{item.version}, {dateAndTime(item.at)}</option>)}</select></label>
        {version !== now && <button type="button" className="btn" disabled={!able} onClick={() => edit(draftOf(version.blueprint, kept.purpose))}>Go back to version {version.version}…</button>}</div>}
      <pre className="kit-exact fields-text" tabIndex={0}>{version.blueprint.system_prompt}</pre>
    </div>}
  </article>;
}

function Editor({ step, draft: first, busy, builtIn, onAsk, onLeave }: { step: "create" | "update"; draft: Draft; busy: boolean; builtIn: Blueprint[]; onAsk: (draft: Draft) => void; onLeave: () => void }) {
  const [draft, setDraft] = useState(first);
  const set = (change: Partial<Draft>) => setDraft((now) => ({ ...now, ...change }));
  const tick = (list: "tools" | "memory", item: string, is: boolean) => setDraft((now) => ({ ...now, [list]: is ? [...now[list], item] : now[list].filter((other) => other !== item && !(item === "read" && other === "edit")) }));
  return <Section title={step === "create" ? "A new agent" : `Change ${first.role}`}>
    <form className="fields" onSubmit={(event) => { event.preventDefault(); onAsk(draft); }}>
      {step === "create" && builtIn.length > 0 && <div className="kit-row"><span className="kit-note">Start from</span>{builtIn.map((print) => <button key={print.role} type="button" className="btn ghost" onClick={() => setDraft({ ...draftOf(print, draft.purpose), role: draft.role })}>{print.role}</button>)}</div>}
      <div className="fields-row">
        <label>Role<input value={draft.role} disabled={step === "update"} required maxLength={40} placeholder="Log Reader" onChange={(event) => set({ role: event.target.value })} /></label>
        <label>What it is for<input value={draft.purpose} required maxLength={160} onChange={(event) => set({ purpose: event.target.value })} /></label>
        <label>Played by<select value={draft.tier} onChange={(event) => set({ tier: event.target.value })}>{Object.entries(TIERS).map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select></label>
      </div>
      <label>Instructions<textarea rows={10} required maxLength={6000} value={draft.instructions} onChange={(event) => set({ instructions: event.target.value })} /></label>
      <div className="fields-row">
        <div role="group" aria-label="Files">
          <label className="fields-check"><input type="checkbox" checked={draft.tools.includes("read")} onChange={(event) => tick("tools", "read", event.target.checked)} /> May read the project</label>
          <label className="fields-check"><input type="checkbox" checked={draft.tools.includes("edit")} disabled={!draft.tools.includes("read")} onChange={(event) => tick("tools", "edit", event.target.checked)} /> May change files in its own worktree</label>
        </div>
        <div role="group" aria-label="Memory">{(["global", "project", "agent"] as const).map((scope) => <label key={scope} className="fields-check"><input type="checkbox" checked={draft.memory.includes(scope)} onChange={(event) => tick("memory", scope, event.target.checked)} /> {scope === "global" ? "Shared memory" : scope === "project" ? "Project memory" : "Its own last results"}</label>)}</div>
      </div>
      <div className="kit-row"><button type="submit" className="btn primary" disabled={busy}>Ask in the chat…</button><button type="button" className="btn ghost" onClick={onLeave}>Cancel</button></div>
    </form>
  </Section>;
}
