import { api } from "../../api";
import { command } from "../backend";

export interface Subject { title: string; detail: string; source: "checks" | "list" | "you" | "watch" }
export interface Step { name: string; state: "done" | "waiting" | "failed"; detail: string }
export interface Proposal {
  id: string; subject: Subject; writers: string[]; reviewer: string | null; checks: string[];
  state: "working" | "ready" | "failed" | "stopped" | "merged"; started: number; doing: string; says: string; files: string[];
  before: string; tried: { by: string; why: string | null }[]; after: string; review: string | null; why: string | null; commit: string | null; tokens: number; outcome: Step[];
}
export interface ProposalsView { proposals: Proposal[]; running: string | null; project: string | null; problem: string | null; subjects: Subject[]; ready: string[]; checks: string[] }

const PATCH = `diff --git a/src/upload.ts b/src/upload.ts
--- a/src/upload.ts
+++ b/src/upload.ts
@@ -31,5 +31,6 @@ export async function upload(file: Blob, tries = 3) {
     if (answer.ok) return answer;
-    await wait(2 ** attempt * 100);
+    // The last answer is final: waiting after it only made the test run out of time.
+    if (attempt + 1 < tries) await wait(2 ** attempt * 100);
   }
   throw new Error("The upload failed.");
`;

// Invented, and the same every time.
let demo: ProposalsView | null = null;
async function demoView(): Promise<ProposalsView> {
  if (demo) return demo;
  const ids = (await api.agents()).filter((agent) => agent.member).slice(0, 2).map((agent) => agent.id), [writer, reviewer = writer] = ids;
  demo = {
    running: null, project: "/projects/image-service", problem: null, ready: ids, checks: ["npm test"],
    subjects: [
      { title: "Fix failed checks at @9a2f1b0 (tests, Windows)", detail: "Reduce the failing assertion to a minimal case. Preserve expectations and timeouts. Compare the affected runners for differences in paths, case and line endings. Reproduce the failure before editing. Rerun the failing check and the full project checks after the fix.", source: "checks" },
      { title: "Say how large an image may be before it is refused", detail: "The limit is in the code and nowhere else.", source: "list" },
    ],
    proposals: [{
      id: "demo", subject: { title: "GitHub's checks fail: test (ubuntu-latest)", detail: "", source: "checks" }, writers: [writer], reviewer, checks: ["npm test"], state: "merged", started: Date.now() - 7_200_000, doing: "",
      says: "Do not wait after the last failed upload, because that wait is what makes the retry test run out of time.", files: ["src/upload.ts", "tests/upload.test.ts"],
      before: "`npm test` fails: upload.test.ts: gives up after three tries (timed out after 1000 ms)", after: "npm test passed",
      tried: [{ by: writer, why: "The review found: tests/upload.test.ts: the longer time limit hides the fault instead of settling it" }, { by: writer, why: null }],
      review: "The wait is gone and the test still counts three tries.", why: null, commit: "77d0e1b2c9", tokens: 19_400,
      outcome: [
        { name: "Merged", state: "done", detail: "It is in the branch you have open." },
        { name: "On GitHub", state: "done", detail: "It is in origin/main." },
        { name: "Checked there", state: "waiting", detail: "The checks are running." },
        { name: "Released", state: "waiting", detail: "No release this computer knows of has it." },
      ],
    }],
  };
  return demo;
}

export const proposalsView = command<{ conversation: string | null }, ProposalsView>("update_proposal_view", demoView);
export const askProposal = command<{ conversation: string; subject: Subject; writer: string }, string>("update_proposal_ask", () => { throw new Error("The demo asks no AI. In the app, a card that says exactly what will happen now waits in the chat."); });
export const stopProposal = command<{ id: string }, void>("update_proposal_stop", () => {});
export const proposalPatch = command<{ id: string }, { patch: string; cut: boolean }>("update_proposal_patch", () => ({ patch: PATCH, cut: false }));
export const askProposalMerge = command<{ id: string }, string>("update_proposal_merge", () => { throw new Error("The demo merges nothing. In the app, a card with the exact commits now waits in the chat."); });
export const removeProposal = command<{ id: string }, void>("update_proposal_remove", ({ id }) => { if (demo) demo = { ...demo, proposals: demo.proposals.filter((one) => one.id !== id) }; });
