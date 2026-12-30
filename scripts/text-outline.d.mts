export interface TextSymbol { kind: string; name: string; from: number; to: number }
export const textOutlineExtensions: ReadonlySet<string>;
export function textLanguage(file: string): { name: string } | null;
export function textSymbols(file: string, text: string): TextSymbol[];
export function outlineText(file: string, text: string, scope?: string, filter?: string, limit?: number): { rows: string[]; omitted: number };
export function bracketFaults(file: string, text: string): string[];
