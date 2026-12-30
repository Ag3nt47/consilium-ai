// The order of a kit table's rows. Numbers sort as numbers, text the way a person reads it
// ("item 9" before "item 10"), and a value that is missing stands last whichever way it is sorted.

const words = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const missing = (value) => value === null || value === undefined || value === "" || Number.isNaN(value);

export function orderRows(rows, valueOf, direction) {
  const sign = direction === "descending" ? -1 : 1;
  return rows.map((row, index) => ({ row, index, value: valueOf(row) })).sort((a, b) => {
    if (missing(a.value) || missing(b.value)) return Number(missing(a.value)) - Number(missing(b.value)) || a.index - b.index;
    const order = typeof a.value === "number" && typeof b.value === "number" ? a.value - b.value : words.compare(String(a.value), String(b.value));
    return order * sign || a.index - b.index;
  }).map(({ row }) => row);
}

/** What a press on a column's heading does: sorts by it, then turns it round. */
export const nextSort = (now, column) => (now?.column === column
  ? { column, direction: now.direction === "ascending" ? "descending" : "ascending" } : { column, direction: "ascending" });
