export const MAX_SOURCE_FILES: number;
export type DraftFile = { name: string; text: string };
export type SourceIssue = {
  index: number; name: string; line: number; column: number; start: number; length: number;
  kind: "syntax" | "type"; code: number; message: string;
};
export type SourceReport = { issues: SourceIssue[]; omitted: number };
export function validateSelection(files: { name: string; size: number }[]): void;
export function createDiagnosticSession(parser: typeof import("typescript-ast"), libraries: Record<string, string>): {
  check(files: DraftFile[]): SourceReport;
  dispose(): void;
};
export function sourceDiagnostics(parser: typeof import("typescript-ast"), files: DraftFile[], libraries: Record<string, string>): SourceReport;
export function formatDiagnostic(issue: SourceIssue): string;
