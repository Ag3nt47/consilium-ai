import { createOutlineSession, type OutlineRequest, type OutlineResult } from "../scripts/source-outline.mjs";
import { createDiagnosticSession, type DraftFile, type SourceReport } from "../scripts/source-diagnostics.mjs";

export type OutlineReply = OutlineResult | { error: string };
export type CheckRequest = { drafts: DraftFile[] };
export type CheckReply = SourceReport | { error: string };

// Only JS/TS needs the compiler. Plain text outlines never load it, and
// declaration files are needed solely when checking a draft.
async function loadParser() { return (await import("typescript-ast")).default; }
const outline = createOutlineSession(loadParser);
let diagnostics: ReturnType<typeof createDiagnosticSession> | undefined;

// The compiler chunk imports shared helpers from this entry. WebKitGTK can
// evaluate it again in the same worker. Keep the handler that owns the file.
self.onmessage ??= async ({ data }: MessageEvent<OutlineRequest | CheckRequest>) => {
  try {
    if ("drafts" in data) {
      if (!diagnostics) {
        const [ts, { libraries }] = await Promise.all([loadParser(), import("./diagnostic-libraries")]);
        diagnostics ??= createDiagnosticSession(ts, libraries);
      }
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
