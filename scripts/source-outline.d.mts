export const SOURCE_LIMIT: number;
export const supportedSourceExtensions: ReadonlySet<string>;
export type SourceOutline = { rows: string[]; omitted: number };
export function outlineSourceText(parser: typeof import("typescript-ast"), file: string, text: string, functionName?: string, filter?: string): SourceOutline;
export type EditRequest = { action: "select"; name: string } | { action: "preview" | "copy"; revision: number; fresh: string };
export type Declaration = { original: string; kind: string; revision: number; start: number; end: number };
export type OutlineRequest = { edit: EditRequest } | { file?: File; functionName?: string; filter?: string };
export type OutlineResult = SourceOutline | Declaration | { replacement: string } | { copy: string };
export function createOutlineSession(parser: typeof import("typescript-ast")): (request: OutlineRequest) => Promise<OutlineResult>;
