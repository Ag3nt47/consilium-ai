import { useCallback, useEffect, useId, useRef, useState } from "react";
import { api, type RuleBook, type RuleBookAudience, type RuleBookDepth, type RuleBooksOverview } from "./api";
import { RuleBookReview } from "./RuleBookReview";
import { wrappedFocusIndex } from "./feature-request.mjs";

/** What a new rule book starts as: the parts Consilium reads, each with a line that says what goes there. */
export function ruleBookTemplate(name: string): string {
  const title = name.split("-").filter(Boolean).map((word) => word[0].toUpperCase() + word.slice(1)).join(" ") || "New rule book";
  return `# ${title}

One line that says what this rule book covers.
Keywords: word, another word, a phrase a request about this would use

## Checklist

- One rule per line. Each is a single statement that can be checked.

## Rules

### Topic

- **Do:** what to do, with an example.
- **Don't:** what not to do.
- **Why:** the reason in one sentence.
`;
}

/** Why `name` cannot be a rule book's name, or "" when it can. Mirrors `name_problem` in `rulebooks.rs`. */
export function ruleBookNameProblem(name: string, taken: string[]): string {
  if (!/^[a-z0-9][a-z0-9-]{0,47}$/.test(name)) {
    return "Use 1 to 48 lower-case letters, digits and hyphens, starting with a letter or digit (for example team-style).";
  }
  return taken.includes(name) ? `There is already a rule book named ${name}.` : "";
}

const AUDIENCES: { id: RuleBookAudience; label: string }[] = [
  { id: "local", label: "Local AIs" },
  { id: "all", label: "Local and cloud AIs" },
  { id: "off", label: "Nobody (rule books off)" },
];

const DEPTHS: { id: RuleBookDepth; label: string }[] = [
  { id: "auto", label: "Decide from each model's size" },
  { id: "core", label: "Core and local reliability rules" },
  { id: "matched", label: "Core, local reliability and matched rule books" },
];

/** A change the person asked for while the open rule book has unsaved edits. */
type Pending = { kind: "open"; name: string } | { kind: "new" } | { kind: "close" };

export function RuleBooks({ conversation, onClose }: {
  /** The open conversation, where the manual check is also posted. */
  conversation: string | null;
  onClose: () => void;
}) {
  const title = useId();
  const dialog = useRef<HTMLDivElement>(null);
  const [overview, setOverview] = useState<RuleBooksOverview | null>(null);
  /** The rule book in the editor; `draft` is one that has not been saved yet. */
  const [open, setOpen] = useState<{ name: string; draft: boolean } | null>(null);
  const [text, setText] = useState("");
  const [saved, setSaved] = useState("");
  const [shipped, setShipped] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const compareButton = useRef<HTMLButtonElement>(null);
  const [naming, setNaming] = useState(false);
  const [newName, setNewName] = useState("");
  const [pending, setPending] = useState<Pending | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");
  const [checking, setChecking] = useState(false);
  const [checked, setChecked] = useState("");
  const dirty = open !== null && text !== saved;
  const book: RuleBook | null = overview?.books.find((candidate) => candidate.name === open?.name) ?? null;

  const changedOnDisk = book?.built_in && (book.edited || shipped !== null);

  function backToEditor() {
    if (busy) return;
    setReviewing(false);
    requestAnimationFrame(() => compareButton.current?.focus());
  }

  const refresh = useCallback(async () => {
    const next = await api.listRuleBooks();
    setOverview(next);
    return next;
  }, []);

  const load = useCallback(async (name: string) => {
    const [body, original] = await api.readRuleBook(name);
    setOpen({ name, draft: false });
    setText(body);
    setSaved(body);
    setShipped(original);
    setReviewing(false);
    setConfirmDelete(false);
    setStatus("");
  }, []);

  useEffect(() => {
    refresh()
      .then((next) => (next.books.length ? load(next.books[0].name) : undefined))
      .catch((reason) => setError(`Couldn't read the rule books: ${reason}`));
  }, [refresh, load]);

  async function run(what: string, work: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (reason) {
      setError(`Couldn't ${what}: ${reason}`);
    } finally {
      setBusy(false);
    }
  }

  function startDraft() {
    setNaming(true);
    setNewName("");
    setPending(null);
  }

  /** Does what was asked for, now that the open rule book has nothing unsaved (or it was discarded). */
  function carryOut(next: Pending) {
    setPending(null);
    if (next.kind === "close") onClose();
    else if (next.kind === "new") startDraft();
    else void run(`open ${next.name}`, () => load(next.name));
  }

  function ask(next: Pending) {
    if (busy) return;
    if (dirty) setPending(next);
    else carryOut(next);
  }

  function createDraft() {
    const name = newName.trim();
    const problem = ruleBookNameProblem(name, overview?.books.map((candidate) => candidate.name) ?? []);
    if (problem) {
      setError(problem);
      return;
    }
    setError("");
    setNaming(false);
    setOpen({ name, draft: true });
    setText(ruleBookTemplate(name));
    setSaved("");
    setShipped(null);
    setStatus("Not saved yet. Fill it in, then Save.");
  }

  const save = (then?: Pending) => run("save the rule book", async () => {
    if (!open) return;
    const result = await api.saveRuleBook(open.name, text);
    await refresh();
    await load(result.name);
    setStatus(`Saved ${result.name}.`);
    if (then) carryOut(then);
  });

  const restore = () => run("restore the rule book", async () => {
    if (!open || !reviewing || !book?.built_in || shipped === null) return;
    await api.restoreRuleBook(open.name, saved);
    await refresh();
    await load(open.name);
    setStatus(`${open.name} is back to the text it shipped with.`);
    requestAnimationFrame(() => dialog.current?.querySelector("textarea")?.focus());
  });

  const remove = () => run("delete the rule book", async () => {
    if (!open) return;
    const name = open.name;
    await api.deleteRuleBook(name);
    const next = await refresh();
    if (next.books.length) await load(next.books[0].name);
    else setOpen(null);
    setStatus(`Deleted ${name}.`);
  });

  const toggle = (name: string, on: boolean) => run(`switch ${name} ${on ? "on" : "off"}`, async () => {
    await api.setRuleBookOn(name, on);
    await refresh();
  });

  const setAudience = (audience: RuleBookAudience) => run("change who gets the rule books", async () => {
    await api.setRuleBooksAudience(audience);
    await refresh();
  });

  const setDepth = (depth: RuleBookDepth) => run("change how much a local AI gets", async () => {
    await api.setRuleBooksDepth(depth);
    await refresh();
  });

  async function check() {
    if (checking) return;
    setChecking(true);
    setChecked("");
    setError("");
    try {
      setChecked(await api.checkRuleBooks(conversation));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setChecking(false);
    }
  }

  // Escape closes from anywhere: a button that has just gone (Restore, Delete) leaves the focus
  // outside the dialog, where its own key handler would not hear it.
  const escape = useRef<() => void>(() => undefined);
  escape.current = () => {
    if (reviewing) backToEditor();
    else if (naming) setNaming(false);
    else if (pending) setPending(null);
    else if (confirmDelete) setConfirmDelete(false);
    else ask({ kind: "close" });
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      escape.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const off = overview?.audience === "off";
  const favourite = overview?.favourite ?? null;

  function contents() {
    if (reviewing && open) {
      return (
        <RuleBookReview titleId={title} name={open.name} draft={text} saved={saved} shipped={shipped}
          busy={busy} back={backToEditor} restore={() => void restore()} />
      );
    }
    return (
      <>
        <h2 id={title}>Rule books</h2>
        <p className="muted small">
          The standards your AIs work to, as files you can read and change. The enabled <strong>core</strong> and <strong>local-reliability</strong> checklists go to every local AI with every request. A larger local model also gets the checklist of the rule book its request is about, and any AI can open a whole
          rule book when it needs the detail. Cloud AIs may add and change rule books for the local AIs; every change they make is reported
          in the conversation.
        </p>
        <div className="rule-books-options">
          <label>
            <span>Who gets them</span>
            <select value={overview?.audience ?? "local"} disabled={!overview || busy} onChange={(event) => void setAudience(event.target.value as RuleBookAudience)}>
              {AUDIENCES.map((audience) => <option key={audience.id} value={audience.id}>{audience.label}</option>)}
            </select>
          </label>
          <label>
            <span>How much a local AI gets</span>
            <select value={overview?.depth ?? "auto"} disabled={!overview || busy || off} onChange={(event) => void setDepth(event.target.value as RuleBookDepth)}>
              {DEPTHS.map((depth) => <option key={depth.id} value={depth.id}>{depth.label}</option>)}
            </select>
          </label>
        </div>
        <div className="rule-books-body">
          <div className="rule-books-side">
            <ul className="rule-books-list" role="list" aria-label="Rule books">
              {(overview?.books ?? []).map((candidate) => (
                <li key={candidate.name} className={`rule-book-row${candidate.name === open?.name ? " is-open" : ""}${candidate.on && !off ? "" : " is-off"}`}>
                  <button
                    type="button"
                    className="rule-book-pick"
                    aria-current={candidate.name === open?.name ? "true" : undefined}
                    onClick={() => candidate.name !== open?.name && ask({ kind: "open", name: candidate.name })}
                  >
                    <strong>{candidate.name}</strong>
                    <small className="muted">{candidate.title}</small>
                    <span className="rule-book-tags">
                      {candidate.always && <small className="rule-book-tag always">Every request</small>}
                      {!candidate.built_in && <small className="rule-book-tag">Added</small>}
                      {candidate.edited && <small className="rule-book-tag">Changed</small>}
                      {candidate.changed_by && candidate.changed_by !== "you" && <small className="rule-book-tag by-ai">by {candidate.changed_by}</small>}
                      {candidate.notes.length > 0 && <small className="rule-book-tag warn">Needs a look</small>}
                    </span>
                  </button>
                  <label className="rule-book-on" title={candidate.on ? `Switch ${candidate.name} off` : `Switch ${candidate.name} on`}>
                    <input type="checkbox" checked={candidate.on} disabled={busy} onChange={(event) => void toggle(candidate.name, event.target.checked)} />
                    <span className="visually-hidden">Use {candidate.name}</span>
                  </label>
                </li>
              ))}
            </ul>
            {naming ? (
              <form
                className="rule-books-new"
                onSubmit={(event) => {
                  event.preventDefault();
                  createDraft();
                }}
              >
                <label>
                  <span className="visually-hidden">Name of the new rule book</span>
                  <input autoFocus value={newName} placeholder="team-style" spellCheck={false} onChange={(event) => setNewName(event.target.value.toLowerCase())} />
                </label>
                <button type="submit" className="btn primary small-btn">Create</button>
                <button type="button" className="btn ghost small-btn" onClick={() => setNaming(false)}>Cancel</button>
              </form>
            ) : (
              <button type="button" className="btn ghost small-btn" disabled={!overview || busy} onClick={() => ask({ kind: "new" })}>New rule book</button>
            )}
          </div>
          <div className="rule-books-editor">
            {open ? (
              <>
                <div className="rule-books-editor-head">
                  <strong>{open.name}.md</strong>
                  {book && (
                    <small className="muted">
                      {book.lines} lines · checklist {book.checklist_chars} characters
                      {book.always && book.questions > 0 ? ` · ${book.questions} check questions` : ""}
                    </small>
                  )}
                </div>
                {book?.notes.map((note) => <p key={note} className="rule-book-note small">{note}</p>)}
                <label className="visually-hidden" htmlFor={`${title}-text`}>Text of {open.name}</label>
                <textarea
                  id={`${title}-text`}
                  className="memory-editor rule-book-text"
                  value={text}
                  spellCheck={false}
                  onChange={(event) => {
                    setText(event.target.value);
                    setStatus("");
                  }}
                />
                {pending ? (
                  <div key="pending" className="rule-books-pending" role="alertdialog" aria-label="Unsaved changes">
                    <span>{open.name} has changes that are not saved.</span>
                    <button type="button" className="btn primary small-btn" disabled={busy} onClick={() => void save(pending)}>Save</button>
                    <button type="button" className="btn ghost small-btn" disabled={busy} onClick={() => { setText(saved); carryOut(pending); }}>Discard</button>
                    <button type="button" className="btn ghost small-btn" onClick={() => setPending(null)}>Keep editing</button>
                  </div>
                ) : confirmDelete ? (
                  <div key="delete" className="rule-books-pending" role="alertdialog" aria-label="Delete rule book">
                    <span>Delete {open.name}? Its file is removed.</span>
                    <button type="button" className="btn danger small-btn" disabled={busy} onClick={() => void remove()}>Delete</button>
                    <button type="button" className="btn ghost small-btn" onClick={() => setConfirmDelete(false)}>Keep it</button>
                  </div>
                ) : (
                  <div key="actions" className="row rule-books-actions">
                    <button type="button" className="btn primary" disabled={busy || !dirty || !text.trim()} onClick={() => void save()}>Save</button>
                    <button type="button" className="btn ghost" disabled={busy || !dirty || open.draft} onClick={() => setText(saved)}>Undo changes</button>
                    {(changedOnDisk || (book?.built_in && dirty)) && (
                      <button ref={compareButton} type="button" className="btn ghost" disabled={busy} onClick={() => {
                        setError("");
                        setReviewing(true);
                      }}>
                        Compare with shipped version
                      </button>
                    )}
                    {book && !book.built_in && (
                      <button type="button" className="btn ghost" disabled={busy} onClick={() => setConfirmDelete(true)}>Delete</button>
                    )}
                    <span className="muted small" role="status">{status}</span>
                  </div>
                )}
              </>
            ) : (
              <p className="muted small">{overview ? "Choose a rule book, or add one." : "Reading the rule books…"}</p>
            )}
          </div>
        </div>
        <div className="rule-books-check">
          <div className="row">
            <span>
              <span className="agent-favorite-star" aria-hidden="true">{"\u2605"}</span>{" "}
              Every local AI is asked the enabled core and reliability check questions when it comes online and the check is due.
              {favourite && <> Ask <strong>{favourite[1]}</strong>, your favourite, manually below.</>}
            </span>
            {favourite && (
              <button type="button" className="btn ghost small-btn" disabled={checking || off} onClick={() => void check()}>
                {checking ? "Asking…" : "Ask it now"}
              </button>
            )}
          </div>
          {checked && <p className="small rule-books-checked" role="status">{checked}</p>}
        </div>
        <div className="row end rule-books-foot">
          {overview && <small className="muted rule-books-dir" title="The folder the rule books are in">{overview.dir}</small>}
          <button type="button" className="btn primary" onClick={() => ask({ kind: "close" })}>Done</button>
        </div>
      </>
    );
  }

  return (
    <div className="modal-backdrop" onClick={() => reviewing ? backToEditor() : ask({ kind: "close" })}>
      <div
        ref={dialog}
        className="modal rule-books"
        role="dialog"
        aria-modal="true"
        aria-labelledby={title}
        aria-busy={busy}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => {
          if (event.key !== "Tab") return;
          const stops = Array.from(
            event.currentTarget.querySelectorAll<HTMLElement>('button, select, textarea, input, [tabindex="0"]'),
          ).filter((stop) => !(stop as HTMLButtonElement).disabled);
          const next = wrappedFocusIndex(stops.indexOf(document.activeElement as HTMLElement), stops.length, event.shiftKey);
          if (next >= 0) {
            event.preventDefault();
            stops[next].focus();
          }
        }}
      >
        {contents()}
        {error && <p className="error small" role="alert">{error}</p>}
      </div>
    </div>
  );
}
