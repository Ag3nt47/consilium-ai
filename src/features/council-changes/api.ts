import { command } from "../backend";

export type ChangeKind = "uncommitted" | "branch" | "mission" | "command";
export interface ChangeSource {
  kind: ChangeKind; repo: string; name: string; title: string; detail: string; agent: string | null;
  ts: number; files: number; added: number; removed: number;
}
export interface ChangeList { sources: ChangeSource[]; note: string }
export const keyOf = (source: ChangeSource) => `${source.kind}:${source.repo}:${source.name}`;

const hour = 3_600_000;
// Invented, for the browser demo.
const source = (kind: ChangeKind, name: string, title: string, detail: string, agent: string | null, ago: number, files: number, added: number, removed: number): ChangeSource =>
  ({ kind, repo: "", name, title, detail, agent, ts: Date.now() - ago * hour, files, added, removed });
const demoList = (): ChangeList => ({
  note: "",
  sources: [
    source("uncommitted", "", "Not committed yet", "Everything in the project folder since the last commit", null, 0, 2, 5, 2),
    source("branch", "consilium/claude", "consilium/claude", "Keep the timer honest while the tab sleeps", "claude", 1, 2, 7, 3),
    source("branch", "consilium/gpt", "consilium/gpt", "Add a pause button", "gpt", 3, 1, 4, 0),
    source("mission", "m1", "Mission: The timer survives a restart", "Between its start and its end", null, 20, 2, 7, 3),
    source("command", "demo-0", "npm run format", "Changed while this command ran", "gpt", 26, 1, 2, 2),
  ],
});
const timer = `diff --git a/src/timer.ts b/src/timer.ts
index 1111111..2222222 100644
--- a/src/timer.ts
+++ b/src/timer.ts
@@ -1,8 +1,11 @@
 export class Timer {
-  private ticks = 0;
-  tick() { this.ticks += 1; }
-  get seconds() { return this.ticks; }
+  private started = 0;
+  private kept = 0;
+  start() { this.started = performance.now(); }
+  pause() { this.kept += performance.now() - this.started; this.started = 0; }
+  get seconds() { return Math.round((this.kept + (this.started ? performance.now() - this.started : 0)) / 1000); }
 }
 
 export const timer = new Timer();
`;
const button = `diff --git a/src/PauseButton.tsx b/src/PauseButton.tsx
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/src/PauseButton.tsx
@@ -0,0 +1,4 @@
+export function PauseButton({ onPause }: { onPause: () => void }) {
+  // The label says what happens next, not what is so now.
+  return <button type="button" onClick={onPause}>Pause</button>;
+}
`;
const format = `diff --git a/src/index.css b/src/index.css
index 4444444..5555555 100644
--- a/src/index.css
+++ b/src/index.css
@@ -3,6 +3,6 @@ body {
 }
 .clock {
-    font-size:48px;
-    letter-spacing:.02em
+  font-size: 48px;
+  letter-spacing: 0.02em;
 }
`;

/** Everything there is to read in the open conversation's project, newest work of each kind first. */
export const listChanges = command<{ conversation: string }, ChangeList>("council_changes_list", demoList);
/** One of them as a Git patch. */
export const readChanges = command<{ conversation: string; kind: ChangeKind; repo: string; name: string }, { patch: string; cut: boolean }>(
  "council_changes_patch",
  ({ kind, name }) => ({ cut: false, patch: kind === "command" ? format : name === "consilium/gpt" ? button : kind === "uncommitted" ? format + button : timer + format }),
);
