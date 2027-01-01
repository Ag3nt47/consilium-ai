import { useState } from "react";
import { num } from "../../fmt";
import { sentence, useEngine } from "../backend";
import { useCapability } from "../capabilities";
import { ApprovalRow, Badge, CapabilitySwitch, Dialog, EmptyState, Section, Tabs } from "../kit";
import type { PanelProps } from "../registry";
import { draftChoices, draftFromHelp, MAX_HELP, type HelpDraft } from "./help-draft.mjs";
import { askHelp, forgetWrapper, readProject, saveWrapper, wrapperFiles, wrapperView, type Opt, type Tool, type WrapperView } from "./api";

const FILES = [{ id: "sh", label: "macOS and Linux" }, { id: "ps1", label: "Windows" }, { id: "skill", label: "What the AIs are told" }] as const;

export function ToolWrappersPanel({ ctx, onClose }: PanelProps) {
  const { on } = useCapability("tool_wrappers");
  const { data, error, refresh } = useEngine(() => wrapperView(), "tool_wrappers/changed", []);
  const [draft, setDraft] = useState<HelpDraft | null>(null);
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const act = async (work: () => Promise<string>) => {
    setBusy(true);
    setSaid(null);
    try { setSaid({ wrong: false, text: await work() }); } catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); } finally { setBusy(false); }
  };
  return (
    <Dialog title="Tool wrappers" note="A small script around a tool that passes on only what you choose. It holds back mistakes; a value can still name any file, so read a command before you approve it." size="wide" onClose={onClose}
      footer={<button type="button" className="btn primary" onClick={onClose}>Done</button>}>
      <CapabilitySwitch id="tool_wrappers" />
      {error && <p className="kit-error" role="alert">The wrappers could not be read: {error}</p>}
      {on && <PastedHelp draft={draft} setDraft={setDraft} tools={data?.tools ?? []} />}
      <Section title="A tool on this computer" note="Its help is read by running it with --help and --version. The chat asks you first, with the exact file.">
        <form className="fields" onSubmit={(event) => { event.preventDefault(); void act(async () => { await askHelp({ conversation: ctx.conversation!, name }); return "A request waits in the chat. The tool shows up here once you approve it there."; }); }}>
          <div className="fields-row"><label>Name of the program<input value={name} onChange={(event) => setName(event.target.value)} placeholder="ffmpeg" maxLength={60} spellCheck={false} /></label>
            <button type="submit" className="btn" disabled={!on || busy || !name.trim() || !ctx.conversation}>Ask to read its help…</button></div>
        </form>
        {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
      </Section>
      {!!data?.projects.length && <Section title="A tool of a project you took apart" note="Read from its source. Nothing of it is run.">
        {data.projects.map((found) => <div key={found.map + found.name} className="kit-row">
          <span><strong>{found.name}</strong> <span className="kit-note">{found.file} of {found.project}</span></span>
          <button type="button" className="btn ghost" disabled={!on || busy} onClick={() => void act(async () => { const tool = await readProject({ map: found.map, name: found.name }); await refresh(); return `${num(tool.described.options.length)} options were found in ${tool.read_from}.`; })}>Read its options</button>
        </div>)}
      </Section>}
      {data && !data.tools.length && <EmptyState title="No tool was read yet.">Name one above, or take a project apart first.</EmptyState>}
      {data?.tools.map((tool) => <ToolCard key={`${tool.id} ${tool.at}`} tool={tool} draft={on ? draft : null} data={data} on={on} refresh={refresh} />)}
    </Dialog>
  );
}

function PastedHelp({ draft, setDraft, tools }: { draft: HelpDraft | null; setDraft: (value: HelpDraft | null) => void; tools: Tool[] }) {
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const make = () => {
    try {
      setDraft(draftFromHelp(text));
      setText("");
      setError("");
    } catch (reason) { setError(sentence(reason)); }
  };
  return <details className="fields-card">
    <summary>Draft a wrapper from pasted help</summary>
    <p className="kit-note">Paste plain --help output including Usage and a Commands or Options table. This stays in the panel. Drafting runs no program and saves nothing.</p>
    <div className="fields">
      <label>Help text<textarea rows={5} spellCheck={false} autoComplete="off" maxLength={MAX_HELP} value={text}
        placeholder={"Usage: scout [OPTIONS] COMMAND\nCommands:\n  status  Show the current state\nOptions:\n  -h, --help  Show help"}
        onChange={(event) => { setText(event.target.value); setError(""); setDraft(null); }} /></label>
      <div className="kit-row">
        <button type="button" className="btn" disabled={!text.trim()} onClick={make}>Draft choices</button>
        <button type="button" className="btn ghost" disabled={!text && !draft} onClick={() => { setText(""); setError(""); setDraft(null); }}>Clear draft</button>
      </div>
      {error && <p role="alert" className="kit-error">{error}</p>}
      {draft && <div role="status">
        <p><strong>{draft.name}</strong> · Suggested entries</p>
        <ul className="fields-list">{draft.entries.map((entry) => <li key={entry}><code>{entry}</code></li>)}</ul>
        <p className="kit-note">Only a few common commands and flags are suggested. Check what they do before saving.</p>
        <p className="kit-note">{tools.some((tool) => draftChoices(tool, draft).length)
          ? "Review the matching entries on the tool below. Start with all boxes clear."
          : "No matching first wrapper is available. Inspect a trusted program below and approve its exact file in chat. Existing wrappers stay unchanged."}</p>
      </div>}
    </div>
  </details>;
}

function ToolCard({ tool, draft, data, on, refresh }: { tool: Tool; draft: HelpDraft | null; data: WrapperView; on: boolean; refresh: () => Promise<void> }) {
  const [allowed, setAllowed] = useState<readonly string[]>(tool.allowed);
  const [open, setOpen] = useState(!tool.allowed.length);
  const [file, setFile] = useState<(typeof FILES)[number]["id"]>("sh");
  const [forgetting, setForgetting] = useState(false);
  const [said, setSaid] = useState<{ wrong: boolean; text: string } | null>(null);
  const { data: files, error } = useEngine(async () => (open && allowed.length ? wrapperFiles({ id: tool.id, allowed: [...allowed] }) : null), undefined, [open, allowed, tool.id]);
  const save = async () => {
    if (!files) return;
    try { setSaid({ wrong: false, text: await saveWrapper({ id: tool.id, allowed: [...allowed], sha256: files.sha256 }) }); await refresh(); } catch (reason) { setSaid({ wrong: true, text: sentence(reason) }); }
  };
  const list = (title: string, items: Opt[]) => items.length > 0 && <div><strong>{title}</strong><div className="fields-checks" role="group" aria-label={`${title} of ${tool.name}`}>{items.map((item) => <label key={item.names[0]} className="fields-check">
    <input type="checkbox" checked={allowed.includes(item.names[0])} onChange={(event) => setAllowed((now) => (event.target.checked ? [...now, item.names[0]] : now.filter((name) => name !== item.names[0])))} />
    <span><code>{item.names.join(", ")}{item.value && ` <${item.value}>`}</code> {item.does}</span>
  </label>)}</div></div>;
  const choices = draftChoices(tool, draft);
  const gitDirectory = !tool.before.length && /^git(?:\.exe)?$/i.test(tool.name) &&
    /(?:^|[\\/])git(?:\.exe)?$/i.test(tool.program) && allowed.includes("-C");
  const commandNote = gitDirectory
    ? "Use the chosen Git command first or after one -C <directory> pair."
    : "The command has to be the first word, before any option.";
  return <article className="fields-card" aria-label={tool.name}>
    <h5>{tool.name} {tool.version && <Badge>{tool.version}</Badge>} <Badge tone={tool.allowed.length ? "good" : "warn"}>{tool.allowed.length ? `Passes on ${tool.allowed.length}` : "No wrapper yet"}</Badge></h5>
    <p className="kit-note">{[tool.program, ...tool.before].join(" ")}. Read from {tool.read_from}: what its author left out there is missing here too.</p>
    <div className="kit-row">
      <button type="button" className="btn ghost" aria-expanded={open} onClick={() => setOpen((now) => !now)}>{open ? "Close" : "Choose what it passes on"}</button>
      <button type="button" className="btn ghost" onClick={() => setForgetting(true)}>Remove…</button>
    </div>
    {open && <div className="fields">
      {choices.length > 0 && !allowed.length && <div>
        <p className="kit-note">Inspected entries matching the draft</p>
        <p><code>{choices.join(" · ")}</code></p>
        <button type="button" className="btn" onClick={() => setAllowed(choices)}>Preview matching choices</button>
      </div>}
      {list("Commands", tool.described.commands)}
      {list("Options", tool.described.options)}
      {tool.described.commands.length > 0 && <p className="kit-note">{tool.described.commands.some((item) => allowed.includes(item.names[0])) ? commandNote : "Without a chosen command it passes on options only: every other word is refused, because it could be a command."}</p>}
      {error && <p className="kit-error" role="alert">{error}</p>}
      {files && <Tabs label="Files that will be written" tabs={FILES} value={file} onChange={setFile}>
        <pre className="kit-exact fields-text" tabIndex={0}>{files[file]}</pre>
        <p className="kit-note">{file === "skill" ? (data.vault_on ? "Goes into the skill vault." : "The skill vault is off, so the AIs are not told of this wrapper.") : file === "sh" ? files.sh_path : files.ps1_path}</p>
      </Tabs>}
      <div className="kit-row"><button type="button" className="btn" disabled={!on || !files} onClick={() => void save()}>Save this wrapper</button></div>
      {said && <p className={said.wrong ? "kit-error" : "kit-note"} role={said.wrong ? "alert" : "status"}>{said.text}</p>}
    </div>}
    {forgetting && <ApprovalRow title={`Remove the wrapper of ${tool.name}?`} why="The tool itself stays. The skill about the wrapper is retired in the vault, so no AI is told to use it." risk="high" approve="Remove" deny="Keep it" onOnce={async () => { await forgetWrapper({ id: tool.id }); await refresh(); }} onDeny={() => setForgetting(false)} />}
  </article>;
}
