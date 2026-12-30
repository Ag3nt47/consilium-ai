import { command } from "../backend";
import type { Repair } from "./repairs.mjs";

export interface View { repairs: Repair[]; commands: string[]; why_not: string | null }

// Invented for the browser demo.
const at = Date.now() - 3_600_000;
let demo: Repair[] = [
  { id: "demo-1", project: "/home/you/lantern", fault: "The total is wrong when a basket is empty", command: "npm test", tries: 3, state: "ready", home: "demo", conversation: "demo-repair", started: at, ended: at + 400_000, base: "4f1c9a7be2d05c", branch: "consilium/repair-demo-1", why: null,
    files: ["src/basket.js", "tests/basket.test.js"], steps: [
      { ts: at, text: "The project as it is: the command passes, so a test for the fault is needed.", passed: true, output: "12 passing" },
      { ts: at + 90_000, text: "Test, try 1: the command fails with tests/basket.test.js.", passed: false, output: "12 passing\n1 failing\n  basket: an empty basket costs 0\n  expected 0, got NaN" },
      { ts: at + 300_000, text: "Try 1: the command passes with the change in src/basket.js.", passed: true, output: "13 passing" },
      { ts: at + 380_000, text: "Run once more with nothing but the committed files: it passes.", passed: true, output: "13 passing" },
    ] },
  { id: "demo-2", project: "/home/you/lantern", fault: "The clock is an hour off in summer", command: "npm test", tries: 2, state: "gave_up", home: "demo", conversation: "demo-repair-2", started: at - 9_000_000, ended: at - 8_000_000, base: "91be03d2aa417e", branch: "consilium/repair-demo-2", why: "No test failed because of this fault after 2 tries, so there was nothing to prove a repair with.", files: [], steps: [
    { ts: at - 9_000_000, text: "The project as it is: the command passes, so a test for the fault is needed.", passed: true, output: "12 passing" },
  ] },
];
const DEMO_PATCH = `diff --git a/src/basket.js b/src/basket.js
@@ -4,3 +4,3 @@ export function total(items) {
-  return items.map((item) => item.price).reduce((a, b) => a + b);
+  return items.map((item) => item.price).reduce((a, b) => a + b, 0);
 }
diff --git a/tests/basket.test.js b/tests/basket.test.js
@@ -20,0 +21,1 @@
+test("an empty basket costs 0", () => assert.equal(total([]), 0));`;

export const repairView = command<{ conversation: string | null }, View>("repair_loop_view", () => ({ repairs: demo, commands: ["npm test"], why_not: null }));
export const askRepair = command<{ conversation: string; fault: string; command: string; tries: number }, string>("repair_loop_ask", () => { throw new Error("The demo runs no command. In the app this puts a request in the chat, and nothing begins before you approve it."); });
export const stopRepair = command<{ id: string }, void>("repair_loop_stop", () => {});
export const repairPatch = command<{ id: string }, string>("repair_loop_patch", () => DEMO_PATCH);
export const mergeRepair = command<{ id: string }, void>("repair_loop_merge", ({ id }) => { demo = demo.map((repair) => (repair.id === id ? { ...repair, state: "merged" } : repair)); });
export const forgetRepair = command<{ id: string }, void>("repair_loop_forget", ({ id }) => { demo = demo.filter((repair) => repair.id !== id); });
