import { command } from "../backend";

export interface Last { ts: number; ok: boolean; ms: number; why: string }
export interface WebTest { id: string; title: string; plan: string; last: Last | null }
export interface WebView {
  browser: { name: string; path: string } | null; show: boolean; tests: WebTest[];
  written: { by: string; plan: string; ts: number }[]; page: string | null; running: string[];
}
export interface Request { method: string; address: string; kind: string; status: number | null; failed: string | null; ms: number | null }
export interface Report {
  ok: boolean; steps: { words: string; ok: boolean; detail: string; ms: number }[]; left: number; ms: number; address: string; title: string;
  outline: { lines: string[]; text: string; unnamed: number; pictures: number; wide: number };
  requests: Request[]; errors: string[]; blocked: [string, number][]; aside: string[]; browser: string;
}
export interface Outcome { report: Report; shots: { name: string; picture: string; before: string | null; changed: number | null }[] }
export interface Step { key: string; at: number; of: number; words: string }

// Invented, for the browser demo. Nothing can be run there, and its made-up result says so.
const plan = (steps: object[]) => JSON.stringify({ steps }, null, 1);
const join = plan([{ open: "http://localhost:5173/join" }, { fill: "Name", text: "Ada" }, { choose: "Plan", option: "Free" }, { click: "Join" }, { expect: "Welcome, Ada" }, { expect_response: "/api/join", status: 201 }, { shot: "after" }]);
let tests: WebTest[] = [
  { id: "demo-1", title: "Someone can join", plan: join, last: { ts: Date.now() - 3_600_000, ok: true, ms: 2_140, why: "" } },
  { id: "demo-2", title: "The front page on a phone", plan: plan([{ size: [390, 844] }, { open: "http://localhost:5173/" }, { expect: "Ridgeline" }, { shot: "phone" }]), last: { ts: Date.now() - 7_200_000, ok: false, ms: 1_320, why: "compare the pictures with the ones kept: “phone” looks different (4.1% of it)." } },
];
let show = false;
const drawn = (colour: string) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="195" height="260"><rect width="195" height="260" fill="#f4f1ea"/><rect width="195" height="60" fill="${colour}"/><path d="M20 90h110M20 110h150M20 130h130" stroke="#99968e" stroke-width="7"/><rect x="20" y="160" width="80" height="26" fill="${colour}"/></svg>`)}`;

export const webView = command<{ conversation: string | null }, WebView>("web_agent_view", () => ({
  browser: { name: "Google Chrome", path: "/usr/bin/google-chrome" }, show, tests, page: null, running: [],
  written: [{ by: "claude", ts: Date.now() - 900_000, plan: plan([{ open: "http://localhost:5173/trail" }, { click: "Elevation" }, { expect: "Summit" }, { shot: "elevation" }]) }],
}));
export const checkPlan = command<{ plan: string }, { steps: string[]; places: string }>("web_agent_check", ({ plan }) => {
  const steps: Record<string, unknown>[] = JSON.parse(plan).steps;
  if (!steps.length) throw new Error("A plan has 1 to 25 steps.");
  const first = steps.find((step) => step.open);
  if (!first) throw new Error("The first step has to open an address: no page is open from before.");
  return { steps: steps.map((step) => Object.entries(step).map(([key, value]) => `${key.replace("_", " ")} ${Array.isArray(value) ? value.join(" by ") : `“${value}”`}`).join(", ")), places: String(first.open).replace(/^https?:\/\/([^/]+).*$/, "$1") };
});
export const saveTest = command<{ id: string | null; title: string; plan: string }, string>("web_agent_save", ({ id, title, plan }) => {
  if (!title.trim()) throw new Error("Give the test a name.");
  const key = id ?? `demo-${Date.now()}`;
  tests = id ? tests.map((test) => (test.id === id ? { ...test, title, plan, last: null } : test)) : [...tests, { id: key, title, plan, last: null }];
  return key;
});
export const deleteTest = command<{ id: string }, void>("web_agent_delete", ({ id }) => { tests = tests.filter((test) => test.id !== id); });
export const runTest = command<{ id: string; tell: string | null }, Outcome>("web_agent_run", ({ id }) => {
  const steps = (JSON.parse(tests.find((test) => test.id === id)?.plan ?? '{"steps":[]}').steps as object[]).map((step) => ({ words: Object.entries(step).map(([key, value]) => `${key.replace("_", " ")} “${value}”`).join(", "), ok: true, detail: "", ms: 180 }));
  const ok = id !== "demo-2";
  if (!ok) steps.push({ words: "compare the pictures with the ones kept", ok, detail: "“phone” looks different (4.1% of it).", ms: 0 });
  const request = (method: string, address: string, kind: string, status: number, ms: number): Request => ({ method, address, kind, status, failed: null, ms });
  return {
    report: { ok, steps, left: 0, ms: 2140, address: "http://localhost:5173/home", title: "Ridgeline", browser: "the demo. Nothing was run",
      outline: { lines: [], text: "", unnamed: 1, pictures: 0, wide: 0 }, errors: ok ? [] : ["TypeError: route is undefined at trail.js:41"], aside: [], blocked: [["fonts.example.com:443", 2]],
      requests: [request("GET", "http://localhost:5173/", "document", 200, 24), request("POST", "http://localhost:5173/api/join", "fetch", 201, 61)] },
    shots: ok ? [{ name: "after", picture: drawn("#2f7d5b"), before: null, changed: 0 }] : [{ name: "phone", picture: drawn("#8a4b2f"), before: drawn("#2f7d5b"), changed: 0.041 }],
  };
});
export const acceptPicture = command<{ id: string; name: string }, void>("web_agent_accept", () => {});
export const stopBrowser = command<{ key: string | null }, void>("web_agent_stop", () => {});
export const showWindow = command<{ on: boolean }, void>("web_agent_show", ({ on }) => { show = on; });
