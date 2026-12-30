import { useMemo, useRef, useState } from "react";
import { dateAndTime, num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Tabs } from "../kit";
import type { PanelProps } from "../registry";
import { askHandoff, changeSkill, previewGitHubSkill, previewHandoff, readIndex, readSkill, saveSkill, vaultView, type Draft, type Skill, type VaultView } from "./api";

type View = "skills" | "handoff" | "index";
const TABS = [{ id: "skills", label: "Skills" }, { id: "handoff", label: "Hand over" }, { id: "index", label: "Index" }] as const;
const EMPTY: Draft = { id: "", title: "", keywords: [], about: "", licence: "", text: "" };
const FROM: Record<string, string> = { written: "Written by you", proposed: "Proposed by an AI", wrapper: "Made with a tool wrapper", imported: "Imported", github: "GitHub" };

export function SkillVaultPanel({ ctx, onClose }: PanelProps) {
  const [view, setView] = useState<View>("skills");
  const { data, error, refresh } = useEngine(() => vaultView(), "skill_vault/changed", []);
  return (
    <Dialog title="Skill vault" note="Instructions you decided to keep. A text that was changed outside Consilium is given to no AI." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="skill_vault" />
      {error && <p className="kit-error" role="alert">The vault could not be read: {error}</p>}
      <Tabs label="What to do" tabs={TABS} value={view} onChange={setView}>
        {data && view === "skills" && <Skills data={data} refresh={refresh} />}
        {data && view === "handoff" && <Handover data={data} ctx={ctx} />}
        {data && view === "index" && <Index data={data} />}
      </Tabs>
    </Dialog>
  );
}

function Skills({ data, refresh }: { data: VaultView; refresh: () => Promise<void> }) {
  const { on } = useCapability("skill_vault");
  const [editing, setEditing] = useState<{ draft: Draft; imported: boolean; old: boolean; github?: string } | null>(null);
  const [error, setError] = useState("");
  const [link, setLink] = useState<string | null>(null);
  const [fetching, setFetching] = useState(false);
  const file = useRef<HTMLInputElement>(null);
  const take = async (picked: File | undefined) => {
    if (!picked) return;
    setError("");
    if (picked.size > 16_384) { setError("A skill is at most 16 KB of plain text. Split it into two."); return; }
    const text = await picked.text(), name = picked.name.replace(/\.[^.]*$/, "");
    setEditing({ imported: true, old: false, draft: { ...EMPTY, id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 48), title: /^#\s+(.+)/m.exec(text)?.[1] ?? name, text } });
  };
  const fetchSkill = async () => {
    if (!link?.trim() || fetching) return;
    setError("");
    setFetching(true);
    try {
      const text = await previewGitHubSkill({ url: link });
      const name = link.trim().split("/").pop()?.replace(/\.md$/i, "") ?? "skill";
      const title = /^#\s+(.+)/m.exec(text)?.[1] ?? name;
      const id = title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 48);
      setEditing({ imported: true, old: false, github: link.trim(), draft: { ...EMPTY, id, title, text } });
    } catch (reason) {
      setError(sentence(reason));
    } finally {
      setFetching(false);
    }
  };
  const edit = async (skill: Skill) => {
    setError("");
    try { setEditing({ imported: false, old: true, draft: { id: skill.id, title: skill.title, keywords: skill.keywords, about: skill.about, licence: skill.licence, text: await readSkill({ id: skill.id, version: skill.version }) } }); }
    catch (reason) { setError(sentence(reason)); }
  };
  if (editing) return <Editor {...editing} onDone={async () => { setEditing(null); setLink(null); await refresh(); }} onLeave={() => setEditing(null)} />;
  return <>
    <div className="kit-row">
      <button type="button" className="btn" disabled={!on} onClick={() => setEditing({ draft: EMPTY, imported: false, old: false })}>Write a skill</button>
      <button type="button" className="btn ghost" disabled={!on} onClick={() => file.current?.click()}>Import a Markdown file…</button>
      <button type="button" className="btn ghost" disabled={!on || fetching} onClick={() => setLink((now) => now === null ? "" : null)}>Follow a GitHub skill…</button>
      <input ref={file} type="file" hidden accept=".md,.txt,text/markdown,text/plain" onChange={(event) => { void take(event.target.files?.[0]); event.target.value = ""; }} />
    </div>
    {link !== null && <form className="fields-row" onSubmit={(event) => { event.preventDefault(); void fetchSkill(); }}>
      <label>GitHub Markdown file URL<input value={link} required disabled={fetching} onChange={(event) => setLink(event.target.value)}
        placeholder="https://github.com/owner/repo/blob/main/SKILL.md" spellCheck={false} /></label>
      <button type="submit" className="btn" disabled={!on || fetching || !link.trim()}>{fetching ? "Downloading…" : "Preview skill"}</button>
    </form>}
    {error && <p className="kit-error" role="alert">{error}</p>}
    {!data.skills.length && <EmptyState title="The vault is empty.">Write a skill, import one, or let an AI propose one in a chat while this is on.</EmptyState>}
    {data.skills.map((skill) => <SkillCard key={skill.id} skill={skill} on={on} edit={() => void edit(skill)} refresh={refresh} />)}
  </>;
}

function SkillCard({ skill, on, edit, refresh }: { skill: Skill; on: boolean; edit: () => void; refresh: () => Promise<void> }) {
  const [open, setOpen] = useState(false);
  const [shown, setShown] = useState(skill.version);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState("");
  const { data: text, error: unread } = useEngine(async () => (open ? readSkill({ id: skill.id, version: shown }) : null), undefined, [open, skill.id, shown]);
  const act = async (what: "retire" | "restore" | "use" | "remove") => {
    setError("");
    try { await changeSkill({ id: skill.id, act: what, version: shown }); await refresh(); } catch (reason) { setError(sentence(reason)); throw reason; }
  };
  const press = (what: "retire" | "restore" | "use") => void act(what).catch(() => undefined);
  return <article className="fields-card" aria-label={skill.title}>
    <h5>{skill.title} <Badge>{skill.id}</Badge> <Badge>Version {skill.version}</Badge> {skill.retired && <Badge tone="off">Retired</Badge>} {skill.problem && <Badge tone="bad">Not used</Badge>}</h5>
    <p>{skill.summary}</p>
    <p className="kit-note">{FROM[skill.origin] ?? skill.origin}{skill.about && `. About ${skill.about}`}{skill.licence && `. Licence ${skill.licence}`}{skill.keywords.length > 0 && `. Given for: ${skill.keywords.join(", ")}`}.</p>
    {skill.github && <p className="kit-note">{skill.github.url} · {skill.retired || skill.github.version !== skill.version ? "Updates paused" : "Follows GitHub updates"}</p>}
    {(skill.problem || error) && <p className="kit-error" role="alert">{skill.problem || error}</p>}
    <div className="kit-row">
      <button type="button" className="btn ghost" aria-expanded={open} onClick={() => setOpen((now) => !now)}>{open ? "Close" : "Read"}</button>
      <button type="button" className="btn ghost" disabled={!on} onClick={edit}>Change</button>
      <button type="button" className="btn ghost" disabled={!on && skill.retired} onClick={() => press(skill.retired ? "restore" : "retire")}>{skill.retired ? "Use again" : "Retire"}</button>
      <button type="button" className="btn ghost" onClick={() => setRemoving(true)}>Remove…</button>
    </div>
    {open && <div className="fields">
      {skill.versions.length > 1 && <div className="fields-row"><label>Version<select value={shown} onChange={(event) => setShown(Number(event.target.value))}>
        {skill.versions.map((item) => <option key={item.version} value={item.version}>{item.version}, {dateAndTime(item.at)}</option>)}
      </select></label>
        {shown !== skill.version && <button type="button" className="btn" disabled={!on} onClick={() => press("use")}>Use version {shown}</button>}</div>}
      {unread ? <p className="kit-error" role="alert">{unread}</p> : <pre className="kit-exact fields-text" tabIndex={0}>{text}</pre>}
      <p className="kit-note">SHA-256 <code>{skill.versions.find((item) => item.version === shown)?.sha256}</code></p>
    </div>}
    {removing && <ApprovalRow title={`Remove ${skill.title} and all its versions?`} why="Retire it instead to keep the text." risk="high" approve="Remove" deny="Keep it" onOnce={() => act("remove")} onDeny={() => setRemoving(false)} />}
  </article>;
}

function Editor({ draft: first, imported, old, github, onDone, onLeave }: { draft: Draft; imported: boolean; old: boolean; github?: string; onDone: () => Promise<void>; onLeave: () => void }) {
  const [draft, setDraft] = useState(first);
  const [words, setWords] = useState(first.keywords.join(", "));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const set = (change: Partial<Draft>) => setDraft((now) => ({ ...now, ...change }));
  const save = async () => {
    setBusy(true);
    setError("");
    try { await saveSkill({ draft: { ...draft, keywords: words.split(",").map((word) => word.trim()).filter(Boolean) }, imported, github }); await onDone(); }
    catch (reason) { setError(sentence(reason)); setBusy(false); }
  };
  return <Section title={old ? `Change ${first.title}` : imported ? "Import a skill" : "Write a skill"} note={github ? "Review this file before saving. If automatic GitHub updates are enabled, later versions from the same source are saved and used." : imported ? "Read the text before saving." : "Use the first line to say when to use the skill."}>
    <form className="fields" onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <div className="fields-row">
        <label>Short name<input value={draft.id} disabled={old} required maxLength={48} placeholder="run-the-tests" onChange={(event) => set({ id: event.target.value })} /></label>
        <label>Title<input value={draft.title} required maxLength={80} onChange={(event) => set({ title: event.target.value })} /></label>
        <label>Given when the request has<input value={words} placeholder="tests, ci" onChange={(event) => setWords(event.target.value)} /></label>
        <label>About<input value={draft.about} maxLength={200} placeholder="A project, a repository or a tool" onChange={(event) => set({ about: event.target.value })} /></label>
        <label>Licence<input value={draft.licence} maxLength={60} placeholder="If it is not yours" onChange={(event) => set({ licence: event.target.value })} /></label>
      </div>
      {github && <p className="kit-note">{github}</p>}
      <label>Text<textarea value={draft.text} rows={14} readOnly={Boolean(github)} required onChange={(event) => set({ text: event.target.value })} /></label>
      {error && <p className="kit-error" role="alert">{error}</p>}
      <div className="kit-row"><button type="submit" className="btn primary" disabled={busy}>{github ? "Save and follow updates" : "Save"}</button><button type="button" className="btn ghost" onClick={onLeave}>Cancel</button></div>
    </form>
  </Section>;
}

function Handover({ data, ctx }: { data: VaultView; ctx: PanelProps["ctx"] }) {
  const { on } = useCapability("skill_vault");
  const [ids, setIds] = useState<readonly string[]>([]);
  const [to, setTo] = useState("");
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const { data: made, error } = useEngine(async () => (ids.length ? previewHandoff({ ids: [...ids] }) : null), "skill_vault/changed", [ids]);
  const member = ctx.members.find((agent) => agent.id === to);
  const ask = async () => {
    if (!ctx.conversation) return;
    setBusy(true);
    setSaid(null);
    try { await askHandoff({ conversation: ctx.conversation, ids: [...ids], to }); setSaid({ wrong: false, text: `A request waits in the chat. ${member?.name ?? to} gets the text once, when you approve it there.` }); }
    catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); } finally { setBusy(false); }
  };
  return <Section title="Hand skills to one AI" note="It sends exactly the text below into this chat, addressed to that AI. That uses its allowance like any message.">
    <div className="fields">
      <div className="fields-checks" role="group" aria-label="Skills to hand over">{data.offers.map((offer) => <label key={offer.id} className="fields-check">
        <input type="checkbox" checked={ids.includes(offer.id)} onChange={(event) => setIds((now) => (event.target.checked ? [...now, offer.id] : now.filter((id) => id !== offer.id)))} />
        <span><strong>{offer.id}</strong> {offer.summary}</span>
      </label>)}</div>
      <div className="fields-row">
        <label>To<select value={to} onChange={(event) => setTo(event.target.value)}><option value="">Choose an AI</option>{ctx.members.map((agent) => <option key={agent.id} value={agent.id}>{agent.name}</option>)}</select></label>
        <button type="button" className="btn" disabled={!on || busy || !made || !member || !ctx.conversation} onClick={() => void ask()}>Ask to send it…</button>
      </div>
      {!on && <p className="kit-note">Turn the vault on above to hand something over.</p>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
      {made && <><pre className="kit-exact fields-text" tabIndex={0} aria-label="The exact text">{made.text}</pre><p className="kit-note">{num(made.chars)} characters, checksum {made.sha256.slice(0, 16)}</p></>}
    </div>
  </Section>;
}

function Index({ data }: { data: VaultView }) {
  const key = useMemo(() => data.skills.map((skill) => `${skill.id} ${skill.version} ${skill.retired}`).join(), [data]);
  const { data: text, error } = useEngine(() => readIndex(), "skill_vault/changed", [key]);
  const [copied, setCopied] = useState("");
  const copy = async () => {
    try { await navigator.clipboard.writeText(text ?? ""); setCopied("Copied."); } catch { setCopied("It could not be copied. Select the text instead."); }
  };
  return <Section title="What the vault holds, without the texts" note="Made to be shared: names, versions, licences and checksums. Nothing sends it anywhere."
    actions={<button type="button" className="btn ghost" disabled={!text} onClick={() => void copy()}>Copy</button>}>
    {error && <p className="kit-error" role="alert">{error}</p>}
    <pre className="kit-exact fields-text" tabIndex={0}>{text}</pre>
    <p className="kit-note" role="status">{copied} It is kept up to date as INDEX.md and index.json in {data.folder}.</p>
  </Section>;
}
