import { command } from "../backend";

export interface Ran { ok: boolean; code: number | null; output: string; took_ms: number }
export interface Changed { path: string; kind: "added" | "changed" | "removed"; more: number; less: number; diff: string }
export interface Report {
  id: string; at_ms: number; workspace: string; lang: string; code: string; check: string; change: Ran; before: Ran | null; after: Ran | null;
  files: Changed[]; ignored: number; beyond: number; outside: string[]; links_made: number; history: boolean; links: number; copied: number; applied: boolean;
}
export interface Offered { id: string; who: string; lang: string; code: string }
export interface View { workspace: string | null; shell: string; offered: Offered[]; kept: Report[] }
export interface Shown { ticket: string; files: number; bytes: number; links: number; history: boolean; risk: string | null }

// The browser demo runs nothing: one invented change with its outcome.
const CODE = "npm pkg set engines.node='>=22'\nsed -i 's/node-version: 20/node-version: 22/' .github/workflows/ci.yml";
const PATCH = "--- a/src/retry.ts\n+++ b/src/retry.ts\n@@ -4,3 +4,3 @@\n export async function retry(work) {\n-  for (let turn = 0; turn < 3; turn++) {\n+  for (let turn = 0; turn < 5; turn++) {\n     const done = await work();";
const outcomeOf = (id: string, lang: string, code: string, check: string): Report => ({
  id, at_ms: Date.now(), workspace: "/home/you/consilium-ai", lang, code, check, history: true, links: 0, copied: 1_204, ignored: 1, beyond: 0, outside: [], links_made: 0, applied: false,
  change: { ok: true, code: 0, output: "", took_ms: 410 }, before: check ? { ok: true, code: 0, output: "214 tests passed", took_ms: 9_800 } : null, after: check ? { ok: false, code: 1, output: "213 tests passed, 1 failed\n  ci.test: expected the workflow to name Node 20", took_ms: 9_900 } : null,
  files: lang === "diff" ? [{ path: "src/retry.ts", kind: "changed", more: 1, less: 1, diff: PATCH.split("\n").slice(2).join("\n") }] : [
    { path: ".github/workflows/ci.yml", kind: "changed", more: 1, less: 1, diff: "@@ -11,7 +11,7 @@ jobs:\n       - uses: actions/checkout@v4\n       - uses: actions/setup-node@v4\n         with:\n-          node-version: 20\n+          node-version: 22\n       - run: npm ci\n" },
    { path: "package.json", kind: "changed", more: 3, less: 0, diff: "@@ -3,6 +3,9 @@\n   \"version\": \"1.4.0\",\n   \"type\": \"module\",\n+  \"engines\": {\n+    \"node\": \">=22\"\n+  },\n   \"scripts\": {\n" },
  ],
});
let kept: Report[] = [];
let waiting: { ticket: string; lang: string; code: string; check: string } | null = null;

export const view = command<{ conversation: string | null }, View>("rehearsal_view", () => ({
  workspace: "/home/you/consilium-ai", shell: "bash", kept, offered: [{ id: "demo#1", who: "claude", lang: "bash", code: CODE }, { id: "demo#0", who: "claude", lang: "diff", code: PATCH }],
}));
export const prepare = command<{ conversation: string; lang: string; code: string; check: string; everything: boolean }, Shown>("rehearsal_prepare", ({ lang, code, check, everything }) => {
  if (/\bsudo\b/.test(`${code}\n${check}`)) throw new Error("A rehearsal does not ask for administrator rights: they reach the whole computer, not only the copy.");
  waiting = { ticket: `demo-${Date.now()}`, lang, code, check };
  return { ticket: waiting.ticket, files: everything ? 38_412 : 1_204, bytes: everything ? 612_000_000 : 14_800_000, links: 0, history: true, risk: code.includes("rm ") ? "it deletes files" : null };
});
export const run = command<{ ticket: string }, Report | null>("rehearsal_run", ({ ticket }) => {
  if (waiting?.ticket !== ticket) throw new Error("That rehearsal ran already, or has waited too long. Get it ready again.");
  const report = outcomeOf(ticket, waiting.lang, waiting.code, waiting.check);
  waiting = null;
  kept = [report, ...kept];
  return report;
});
export const stop = command<{ ticket: string }, void>("rehearsal_stop", () => {});
export const takeOver = command<{ id: string }, boolean>("rehearsal_take_over", ({ id }) => { kept = kept.map((one) => (one.id === id ? { ...one, applied: true } : one)); return true; });
export const forget = command<{ id: string }, void>("rehearsal_forget", ({ id }) => { kept = kept.filter((one) => one.id !== id); });
