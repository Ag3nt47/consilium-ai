export type SortDirection = "ascending" | "descending";
export interface Sort { column: string; direction: SortDirection }
export function orderRows<Row>(rows: readonly Row[], valueOf: (row: Row) => string | number | null | undefined, direction: SortDirection): Row[];
export function nextSort(now: Sort | null, column: string): Sort;
