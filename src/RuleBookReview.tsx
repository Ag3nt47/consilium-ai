import { useMemo, useState } from "react";
import { ComparisonTable } from "./SideBySide";
import { filesOf } from "./side-by-side.mjs";
import { skillPatch } from "./features/github-updates/review.mjs";
import "./rule-book-review.css";

const PAGE_ROWS = 200;
const lines = (n: number) => n === 1 ? "1 line" : `${n} lines`;

/** Reuse the bounded, plain-text alignment used for reviewing changes to AI skills. */
export function RuleBookReview({ titleId, name, draft, saved, shipped, busy, back, restore }: {
  titleId: string;
  name: string;
  draft: string;
  saved: string;
  /** Null means the saved text is already the shipped version. */
  shipped: string | null;
  busy: boolean;
  back: () => void;
  restore: () => void;
}) {
  const dirty = draft !== saved;
  const [showDraft, setShowDraft] = useState(dirty);
  const [changesOnly, setChangesOnly] = useState(true);
  const [start, setStart] = useState(0);
  const current = showDraft ? draft : saved;
  const label = showDraft ? "Unsaved draft" : "Saved text";
  const file = useMemo(() => filesOf(skillPatch(current, shipped ?? saved))[0], [current, saved, shipped]);
  const rows = useMemo(() => changesOnly
    ? file.rows.filter((row) => row.gap === undefined && row.left?.text !== row.right?.text)
    : file.rows, [file, changesOnly]);
  const end = Math.min(start + PAGE_ROWS, rows.length);

  return (
    <section className="rule-book-review">
      <h2 id={titleId}>Compare {name}.md</h2>
      <div className="rule-books-actions">
        <button type="button" autoFocus className="btn ghost small-btn" disabled={busy} onClick={back}>Back to editor</button>
        {dirty && shipped !== null && (
          <button type="button" className="btn ghost small-btn" disabled={busy} onClick={() => {
            setStart(0);
            setShowDraft(!showDraft);
          }}>{showDraft ? "Compare saved text" : "Compare draft"}</button>
        )}
        <label className="row small">
          <input type="checkbox" checked={changesOnly} onChange={(event) => {
            setStart(0);
            setChangesOnly(event.target.checked);
          }} />
          Only show changes
        </label>
      </div>
      <p className="small" role="status">
        {file.removed || file.added
          ? `− ${label} (${lines(file.removed)} removed) · + Shipped text (${lines(file.added)} added)`
          : `${label} matches the shipped text.`}
      </p>
      {rows.length > 0 && (
        <div key={`${label}-${changesOnly}-${start}`} className="sbs-scroll" tabIndex={0} role="region" aria-label={`${label} compared with shipped text`}>
          <ComparisonTable rows={rows.slice(start, end)} before={label} after="Shipped text" />
        </div>
      )}
      {rows.length > PAGE_ROWS && (
        <div className="rule-books-actions">
          <button type="button" className="btn ghost small-btn" disabled={start === 0} onClick={() => setStart(start - PAGE_ROWS)}>Previous rows</button>
          <span className="small" role="status">{start + 1}–{end} of {rows.length} rows</span>
          <button type="button" className="btn ghost small-btn" disabled={end === rows.length} onClick={() => setStart(end)}>Next rows</button>
        </div>
      )}
      {shipped === null ? (
        <p className="muted small">Your saved text is already the shipped version. Use Undo changes in the editor to discard the draft.</p>
      ) : showDraft ? (
        <p className="muted small">You have unsaved changes. Compare the saved text before restoring.</p>
      ) : (
        <div className="rule-books-pending">
          <span>Restoring replaces the saved text{dirty ? " and discards your unsaved draft" : ""}.</span>
          <button type="button" className="btn danger small-btn" disabled={busy} onClick={restore}>
            Restore shipped version
          </button>
        </div>
      )}
    </section>
  );
}
