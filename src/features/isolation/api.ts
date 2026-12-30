import { command } from "../backend";
import type { IsolationSettings, IsolationView } from "./words.mjs";

// Invented for the browser demo: a Linux computer with bubblewrap and Docker, no virtualisation.
let demo: IsolationView = {
  settings: { floor: "copy", network: false, image: "", emulate: false },
  rungs: [
    { rung: "machine", state: "missing", detail: "This computer gives no access to hardware virtualisation (/dev/kvm). An emulated machine can be allowed below; it takes half a minute or more to start." },
    { rung: "container", state: "missing", detail: "No container image is chosen. Consilium only uses one that is already on this computer." },
    { rung: "sandbox", state: "works", detail: "bubblewrap" },
    { rung: "copy", state: "works", detail: "Protects the project folder, and nothing else on the computer." },
  ],
  used: "sandbox", copy_possible: true, images: ["debian:stable-slim", "node:22"],
  copies: [{ id: "0d5c1f6e-demo", ts: Date.now() - 1_200_000, conversation: "demo", agent: "claude", project: "/projects/notes", files: ["M src/store.ts", "A src/store.test.ts"] }],
};
const DEMO_PATCH = "diff --git a/src/store.ts b/src/store.ts\n--- a/src/store.ts\n+++ b/src/store.ts\n@@ -1,3 +1,4 @@\n import { read } from \"./disk\";\n+import { merge } from \"./merge\";\n ";

export const isolationView = command<{ conversation: string | null }, IsolationView>("isolation_view", () => demo);
/** Tests every kind for real. It can take a while; the window is told after each. */
export const checkIsolation = command<object, void>("isolation_check", () => {});
export const saveIsolation = command<{ settings: IsolationSettings }, void>("isolation_save", ({ settings }) => {
  const rungs = demo.rungs.map((row) => (row.rung !== "container" ? row : settings.image ? { ...row, state: "works" as const, detail: `a container (docker, ${settings.image})` } : { ...row, state: "missing" as const, detail: "No container image is chosen. Consilium only uses one that is already on this computer." }));
  const order = rungs.map((row) => row.rung), floor = order.indexOf(settings.floor);
  demo = { ...demo, settings, rungs, used: rungs.find((row, at) => at <= floor && row.state === "works")?.rung ?? null };
});
export const copyPatch = command<{ id: string }, string>("isolation_patch", () => DEMO_PATCH);
export const settleCopy = command<{ id: string; bring: boolean }, void>("isolation_settle", ({ id }) => { demo = { ...demo, copies: demo.copies.filter((copy) => copy.id !== id) }; });
