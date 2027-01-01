import { useState } from "react";
import { command, sentence } from "../backend";
import { ApprovalRow, Dialog } from "../kit";
import type { PanelProps } from "../registry";
import { editorText, noteEdit, type Note } from "./project-note.mjs";
import "../fields.css";

const files = [
  ["projectbrief.md", "Project brief", "Goals, limits and what is out of scope."],
  ["techContext.md", "Technical notes", "Tools, build steps and checks."],
  ["activeContext.md", "Current work", "What is in progress and what comes next."],
  ["decisionLog.md", "Decisions", "Choices the team made and why."],
] as const;
type FileName = typeof files[number][0];
type Request = { conversation: string; workspace: string; name: FileName; edit?: ReturnType<typeof noteEdit> };
const examples = new Map<string, Note>();
const projectNote = command<{ request: Request }, Note>("project_memory_note", ({ request }) => {
  const { name, workspace, edit } = request;
  const example = files.find(([file]) => file === name)!;
  const key = JSON.stringify([workspace, name]);
  const note = examples.get(key) ?? { root: workspace, revision: "1", content: "# " + example[1] + "\n\n" + example[2] + "\n" };
  if (!edit) return note;
  if (edit.base !== note.revision || edit.root !== workspace) throw new Error("The example changed. Compare your draft with the latest version.");
  const next = { root: workspace, content: edit.content, revision: String(Number(note.revision) + 1) };
  examples.set(key, next);
  return next;
});

export function ProjectMemory({ ctx, onClose }: PanelProps) {
  const conversation = ctx.inApp ? ctx.conversation : "example";
  const workspace = ctx.inApp ? ctx.workspace : "Example project";
  const [opened, setOpened] = useState<{ scope: Omit<Request, "edit">; note: Note } | null>(null);
  const [draft, setDraft] = useState("");
  const [latest, setLatest] = useState<Note | null>(null);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [confirm, setConfirm] = useState<"close" | "discard" | null>(null);
  const dirty = !!opened && editorText(opened.note.content) !== draft;
  const moved = opened && (opened.scope.conversation !== conversation || opened.scope.workspace !== workspace);
  const changed = !!latest && latest.revision !== opened?.note.revision;
  const close = () => {
    if (!pending) dirty ? setConfirm("close") : onClose();
  };

  function show(scope: Omit<Request, "edit">, note: Note) {
    setOpened({ scope, note });
    setDraft(editorText(note.content));
    setLatest(null);
  }

  async function act(action: "open" | "compare" | "save", name: FileName) {
    if (!conversation || !workspace || pending || confirm || (dirty && action === "open")) return;
    if (action !== "open" && (!opened || moved || opened.scope.name !== name)) return;
    const scope = { conversation, workspace, name };
    setPending(true);
    setNotice("");
    setError("");
    try {
      const edit = action === "save" && opened ? noteEdit(opened.note, draft) : undefined;
      const note = await projectNote({ request: { ...scope, edit } });
      if (action === "compare" && opened) {
        if (note.root !== opened.note.root) throw new Error("The folder changed. Reopen project memory.");
        setLatest(note);
        if (note.revision === opened.note.revision) setNotice("The original file is still current.");
      } else {
        show(scope, note);
        if (action === "save") setNotice(ctx.inApp ? "Saved to the project folder." : "Saved in this example only.");
      }
    } catch (reason) {
      setError(sentence(reason));
    } finally {
      setPending(false);
    }
  }

  return <Dialog size="wide" title="Project memory" onClose={close}
    note={ctx.inApp ? "These files may be included in AI requests when project memory is on. Keep secrets out." : "Example notes only. Nothing here changes files on your computer."}
    footer={confirm ? <ApprovalRow title="Discard unsaved changes?" approve={confirm === "close" ? "Discard and close" : "Discard draft"}
      deny="Keep editing" onDeny={() => setConfirm(null)} onOnce={() => {
        if (confirm === "close") return onClose();
        if (opened) show(opened.scope, latest ?? opened.note);
        setConfirm(null);
        setNotice("");
        setError("");
      }} /> : <>
      {dirty && opened && <>
        <button type="button" className="btn ghost" disabled={pending} onClick={() => setConfirm("discard")}>Discard…</button>
        <button type="button" className="btn" disabled={pending || !!moved} onClick={() => void act("compare", opened.scope.name)}>Compare with file</button>
        <button type="button" className="btn primary" disabled={pending || !!moved || changed} onClick={() => void act("save", opened.scope.name)}>Save note</button>
      </>}
      <button type="button" className="btn" disabled={pending} onClick={close}>Done</button>
    </>}>
    <p className="kit-note">{workspace && conversation ? workspace : "Select a conversation with a project folder."}</p>
    <div className="kit-row" role="group" aria-label="Project notes">
      {files.map(([name, label, hint]) => <button key={name} type="button" className="btn" disabled={dirty || pending || !workspace || !conversation}
        aria-pressed={!moved && opened?.scope.name === name} title={hint + " memory/" + name} onClick={() => void act("open", name)}>{label}</button>)}
    </div>
    {pending && <p role="status">Working…</p>}
    {notice && <p role="status">{notice}</p>}
    {error && <p className="kit-error" role="alert">{error}</p>}
    {moved && <p className="kit-error" role="alert">Your conversation or project changed. Return to the original project to save this draft.</p>}
    {opened && <div className="fields">
      <label>{opened.note.root}/memory/{opened.scope.name}{dirty && " · Unsaved"}
        <textarea aria-label="Project note" rows={11} value={draft} readOnly={pending || !!confirm || !!moved} spellCheck={false}
          onChange={(event) => { setDraft(event.target.value); setNotice(""); }} />
      </label>
      {latest && changed && !moved && <label>The file changed. Copy your edits before discarding this draft to load the latest version.
        <textarea aria-label="Latest version" rows={7} value={latest.content} readOnly />
      </label>}
    </div>}
    {!opened && !pending && <p className="kit-note">Choose an existing note in the memory folder. Each file can hold up to 512 KiB of UTF-8 text.</p>}
  </Dialog>;
}
