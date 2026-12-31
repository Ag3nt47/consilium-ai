import { useMemo, useState, type ReactNode } from "react";
import { nextSort, orderRows, type Sort } from "./table-order.mjs";

export interface Column<Row> {
  id: string;
  label: string;
  /** Figures stand at the right edge, in digits of equal width. */
  figure?: boolean;
  /** The value it is sorted by. A column without one is not sorted. */
  sort?: (row: Row) => string | number | null | undefined;
  render: (row: Row) => ReactNode;
}

/** Rows of facts. A heading that can sort is a button; the heading row stays in view. */
export function DataTable<Row>({ caption, columns, rows, rowKey, firstSort = null, empty = "Nothing yet.", height }: {
  /** Says what the table is, for a screen reader. */
  caption: string;
  columns: readonly Column<Row>[];
  rows: readonly Row[];
  rowKey: (row: Row) => string;
  firstSort?: Sort | null;
  empty?: ReactNode;
  /** The most it may take before it scrolls by itself, such as "40vh". */
  height?: string;
}) {
  const [sort, setSort] = useState<Sort | null>(firstSort);
  const by = columns.find((column) => column.id === sort?.column)?.sort;
  const shown = useMemo(() => (by && sort ? orderRows(rows, by, sort.direction) : rows), [rows, by, sort]);
  if (!rows.length) return <div className="kit kit-table-empty" role="status">{empty}</div>;
  return (
    <div className="kit kit-table" tabIndex={0} role="group" aria-label={caption} style={height ? { maxHeight: height } : undefined}>
      <table>
        <caption className="visually-hidden">{caption}</caption>
        <thead>
          <tr>{columns.map((column) => (
            <th key={column.id} scope="col" data-figure={column.figure || undefined}
              aria-sort={column.sort ? (sort?.column === column.id ? sort.direction : "none") : undefined}>
              {column.sort ? <button type="button" onClick={() => setSort((now) => nextSort(now, column.id))}>{column.label}<span aria-hidden="true" /></button> : column.label}
            </th>
          ))}</tr>
        </thead>
        <tbody>
          {shown.map((row) => <tr key={rowKey(row)}>{columns.map((column) => <td key={column.id} data-figure={column.figure || undefined}>{column.render(row)}</td>)}</tr>)}
        </tbody>
      </table>
    </div>
  );
}
