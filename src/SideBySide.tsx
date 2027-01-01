import { useMemo, useState } from "react";
import { filesOf, type PatchFile, type PatchLine, type PatchRow } from "./side-by-side.mjs";
import "./side-by-side.css";

/** Rows drawn at once: a generated file can have many thousands. */
const ROWS = 400;

function Side({ line, other, mark }: { line: PatchLine | null; other: PatchLine | null; mark: "gone" | "come" }) {
  const changed = line && line.text !== other?.text;
  return (
    <>
      <td className={line ? "sbs-n" : "sbs-n sbs-n-none"}>{line?.n}</td>
      <td className={line ? (changed ? `sbs-${mark}` : "") : "sbs-none"}>
        {/* Color alone does not tell everyone which side changed. */}
        {changed && <span className="sbs-mark" aria-label={mark === "gone" ? "removed" : "added"}>{mark === "gone" ? "−" : "+"}</span>}
        {line?.text}
      </td>
    </>
  );
}

/** The caller limits the rows in view, even for very large changes. */
export function ComparisonTable({ rows, before, after }: { rows: PatchRow[]; before: string; after: string }) {
  return (
    <table className="sbs">
      <colgroup><col className="sbs-col-n" /><col /><col className="sbs-col-n" /><col /></colgroup>
      <thead><tr><th colSpan={2} scope="colgroup">{before}</th><th colSpan={2} scope="colgroup">{after}</th></tr></thead>
      <tbody>
        {rows.map((row, at) => row.gap !== undefined
          ? <tr key={at} className="sbs-gap"><td colSpan={4}>{row.gap || "⋯"}</td></tr>
          : <tr key={at} className={row.left && row.right && row.left.text === row.right.text ? "sbs-same" : undefined}><Side line={row.left} other={row.right} mark="gone" /><Side line={row.right} other={row.left} mark="come" /></tr>)}
      </tbody>
    </table>
  );
}

function File({ file, open }: { file: PatchFile; open: boolean }) {
  const [shown, setShown] = useState(ROWS);
  const [isOpen, setOpen] = useState(open);
  return (
    <details open={isOpen} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary><code>{file.path}</code> <small>{file.how === "renamed" ? `renamed from ${file.from}` : file.how}, +{file.added} −{file.removed}</small></summary>
      {isOpen && (
        <div className="sbs-scroll" tabIndex={0} role="region" aria-label={`Changes in ${file.path}`}>
          <ComparisonTable rows={file.rows.slice(0, shown)} before="Before" after="After" />
          {file.rows.length > shown && <button type="button" className="btn small-btn" onClick={() => setShown(shown + ROWS * 5)}>Show more ({file.rows.length - shown} rows left)</button>}
        </div>
      )}
    </details>
  );
}

/** A Git patch with the old file on the left and the new one on the right. */
export function SideBySide({ patch, cut }: { patch: string; cut: boolean }) {
  const files = useMemo(() => filesOf(patch), [patch]);
  if (files.length === 0) return <p className="muted small">Nothing was changed.</p>;
  return (
    <div className="sbs-files">
      {files.map((file, at) => <File key={`${at} ${file.path}`} file={file} open={files.length <= 3} />)}
      {cut && <p className="small">There is more than can be shown here. Look at the branch itself before you merge it.</p>}
    </div>
  );
}
