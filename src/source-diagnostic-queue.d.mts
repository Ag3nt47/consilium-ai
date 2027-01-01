import type { CheckReply, CheckRequest } from "./source-outline.worker";

export function createDiagnosticQueue(makeWorker: () => Worker, publish: (result: CheckReply) => void): {
  check(drafts: CheckRequest["drafts"], debounce?: boolean): void;
  cancel(): void;
};
