import ts from "typescript-ast";
import { createOutlineSession } from "../scripts/source-outline.mjs";
import { createDiagnosticSession, type DraftFile, type SourceReport } from "../scripts/source-diagnostics.mjs";

export type OutlineRequest = { file?: File; functionName: string; filter: string };
export type OutlineReply = { rows: string[]; omitted: number } | { error: string };
export type CheckRequest = { drafts: DraftFile[] };
export type CheckReply = SourceReport | { error: string };

const outline = createOutlineSession(ts);
// Vite includes only these declarations in the local worker. No workspace discovery,
// network resolution or project configuration is needed.
const libraries = import.meta.glob<string>([
  "../node_modules/typescript-ast/lib/lib.es20{15,16,17,18,19,20,21}*.d.ts",
  "../node_modules/typescript-ast/lib/lib.{es5,dom*,decorators*,scripthost,webworker.importscripts}.d.ts",
], { query: "?raw", eager: true, import: "default" });

const diagnostics = createDiagnosticSession(ts, libraries);

self.onmessage = async ({ data }: MessageEvent<OutlineRequest | CheckRequest>) => {
  try {
    if ("drafts" in data) {
      self.postMessage(diagnostics.check(data.drafts));
      return;
    }
    const result: OutlineReply = await outline(data);
    self.postMessage(result);
  } catch (failure) {
    const result: OutlineReply = { error: failure instanceof Error ? failure.message : "Could not read the source file." };
    self.postMessage(result);
  }
};
