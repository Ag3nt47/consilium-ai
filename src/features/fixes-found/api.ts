import { command } from "../backend";

export interface Fix {
  id: string; title: string; detail: string; agent: string; found: number; workspace: string; project: string | null;
  commit: string | null; landed: string | null; state: "open" | "waiting" | "needs_you" | "on_main" | "dismissed"; said: string;
}
export interface FixesView { entries: Fix[]; running: string | null }

// Invented, and the same every time.
const at = { agent: "claude", workspace: "/projects/image-service", project: "/projects/image-service", landed: null };
let demo: Fix[] = [
  { ...at, id: "demo1", title: "The upload test counts one retry too many", detail: "Found while the resize page was built.", found: Date.now() - 1_200_000, commit: "4be19d07a2", state: "needs_you", said: "`npm test` fails on the newest main with it: upload.test.ts: gives up after three tries" },
  { ...at, id: "demo2", title: "An empty file name is accepted", detail: "The form sends it and the server stores it without a name.", found: Date.now() - 2_400_000, commit: null, state: "open", said: "" },
  { ...at, id: "demo3", title: "Retries never stop when the server is down", detail: "The limit was read after the loop.", found: Date.now() - 5_400_000, commit: "c02f7e91bd", landed: "c02f7e91bd", state: "on_main", said: "Checked first: npm test." },
];
const set = (id: string, change: Partial<Fix>) => { demo = demo.map((one) => (one.id === id ? { ...one, ...change } : one)); };

export const fixesView = command<object, FixesView>("fixes_found_view", () => ({ entries: demo, running: null }));
export const pushFix = command<{ id: string }, void>("fixes_found_push", () => { throw new Error("The demo pushes nothing. In the app, the fix is checked on the newest main and then pushed."); });
export const dismissFix = command<{ id: string; dismissed: boolean }, void>("fixes_found_dismiss", ({ id, dismissed }) => {
  const one = demo.find((fix) => fix.id === id);
  set(id, { state: dismissed ? "dismissed" : one?.commit ? "waiting" : "open", said: "" });
});
