export interface Row { kind: string; a: string; b: string }
export interface Form { rows: Row[]; also: string }
export const STEPS: readonly { kind: string; label: string; first: string; hint: string; second?: string; secondLabel?: string; number?: boolean; optional?: boolean }[];
export function rowsOf(json: string): Form | null;
export function planOf(form: Form): string;
