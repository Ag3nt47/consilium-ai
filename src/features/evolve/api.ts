import { api } from "../../api";
import { command, sentence } from "../backend";
import type { Plan, Run } from "./runs.mjs";

export interface EvolveView { runs: Run[]; running: string | null; project: string | null; problem: string | null; ready: string[]; checks: string[] }

const PATCH = `diff --git a/src/resize.ts b/src/resize.ts
--- a/src/resize.ts
+++ b/src/resize.ts
@@ -11,9 +11,8 @@ export function resize(image: Pixels, width: number, height: number) {
   const out = new Uint8ClampedArray(width * height * 4);
-  for (let x = 0; x < width; x++) {
-    for (let y = 0; y < height; y++) {
-      const from = sample(image, x / width, y / height);
+  for (let y = 0, at = 0; y < height; y++) {
+    const row = Math.floor((y / height) * image.height) * image.width;
+    for (let x = 0; x < width; x++, at += 4) {
+      const from = (row + Math.floor((x / width) * image.width)) * 4;
       copyPixel(image.data, from, out, at);
     }
   }
`;

// Invented, and the same every time: one finished run of the demo's own council.
let demo: EvolveView | null = null;
export async function demoView(): Promise<EvolveView> {
  if (demo) return demo;
  const ids = (await api.agents()).filter((agent) => agent.member).slice(0, 2).map((agent) => agent.id), [one, other = one] = ids, start = Date.now() - 5_400_000;
  const score = (value: number, spread: number) => ({ value, spread });
  demo = {
    running: null, project: "/projects/image-service", problem: null, ready: ids, checks: ["npm test", "npx tsc --noEmit"],
    runs: [{
      id: "demo", conversation: "demo", project: "/projects/image-service", base: "8f2c1d7a40", checks: ["npm test", "npx tsc --noEmit"], state: "ready", started: start, ended: start + 2_160_000, doing: "", why: null,
      plan: { goal: "Resize an image in less time", files: ["src/resize.ts"], measure: "node bench/resize.mjs", reading: "score", better: "lower", rounds: 3, children: 3, agents: ids },
      candidates: [
        { number: 0, round: 0, made: "start", parents: [], by: "", idea: "The project as it is", commit: "8f2c1d7a40", score: score(412.6, 9.2), why: null },
        { number: 1, round: 1, made: "changed", parents: [0], by: one, idea: "Walk the rows before the columns, so the memory is read in order", commit: "a1", score: score(301.4, 6.1), why: null },
        { number: 2, round: 1, made: "changed", parents: [0], by: other, idea: "Take the bounds check out of the inner loop", commit: "a2", score: null, why: "`npm test` fails: resize.test.ts: an image one pixel wide reads past its end" },
        { number: 3, round: 1, made: "changed", parents: [0], by: one, idea: "Work out the row offset once for each row", commit: "a3", score: score(338.9, 7.7), why: null },
        { number: 4, round: 2, made: "combined", parents: [1, 3], by: "", idea: "#1 and #3 together", commit: "a4", score: score(262.8, 5.4), why: null },
        { number: 5, round: 2, made: "changed", parents: [1], by: other, idea: "Copy four bytes at once through a 32-bit view", commit: "a5", score: score(305.2, 8.8), why: null },
        { number: 6, round: 2, made: "changed", parents: [0], by: one, idea: "Reuse the output buffer", commit: "a6", score: score(410.1, 11.3), why: null },
        { number: 7, round: 3, made: "changed", parents: [4], by: other, idea: "Drop a cast that changes nothing", commit: "a7", score: null, why: "It is the same as one that was tried already." },
      ],
      best: 4, proof: [score(414.2, 8.3), score(263.5, 5.9)], commit: "c40b77e912", tokens: 48_210,
    }],
  };
  return demo;
}

export const evolveView = command<{ conversation: string | null }, EvolveView>("evolve_view", demoView);
export const evolveFiles = command<{ conversation: string }, string[]>("evolve_files", () => ["bench/resize.mjs", "src/cache.ts", "src/resize.ts", "src/server.ts", "tests/resize.test.ts"]);
/** The engine puts a card in the chat; nothing runs before the person says yes to it. */
export const askEvolve = command<{ conversation: string; plan: Plan }, string>("evolve_ask", () => { throw new Error("The demo runs nothing. In the app, a card with the exact commands now waits in the chat."); });
export const stopEvolve = command<{ id: string }, void>("evolve_stop", () => {});
export const evolvePatch = command<{ id: string }, { patch: string; cut: boolean }>("evolve_patch", () => ({ patch: PATCH, cut: false }));
export const askEvolveMerge = command<{ id: string }, string>("evolve_merge", () => { throw new Error("The demo merges nothing. In the app, a card with the exact commits now waits in the chat."); });
export const removeEvolve = command<{ id: string }, void>("evolve_remove", ({ id }) => { if (demo) demo = { ...demo, runs: demo.runs.filter((run) => run.id !== id) }; });
/** For a caught error, in one sentence. */
export const said = (error: unknown) => sentence(error);
