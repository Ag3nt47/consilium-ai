export interface Fact { ts: number; kind: string; fields: Record<string, unknown> }
export interface FactRow { id: string; name: string; answers: number; tokens: number | null; stoodIn: number; failed: number; last: number | null }
export function factRows(facts: readonly Fact[], nameOf?: (id: string) => string): FactRow[];
