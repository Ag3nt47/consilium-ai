import { command } from "../backend";
import type { Finding, Review, Severity } from "./findings.mjs";

export interface Rule { id: string; title: string; severity: Severity; control: string; why: string; origin: "built_in" | "yours" | "project"; on: boolean }
export interface View { projects: string[]; why_none: string | null; reviews: Review[]; rules: Rule[]; problems: string[]; own_rules: string; reading: string[] }

// The browser demo: invented changes of an invented project, and the engine's own rules in short.
const HOUR = 3_600_000;
const RULES: Rule[] = ([
  ["secret-in-change", "A password or key in the change", "serious", "CWE-798", "A secret that is committed stays in the history. Take it out, and replace the key where it was issued."],
  ["tls-check-off", "Certificates are not checked", "serious", "CWE-295", "Anyone on the way can read and change such a connection."],
  ["sql-from-text", "A database question is put together from text", "warning", "CWE-89", "Text from outside can change what the question does. Pass values as parameters."],
  ["open-listener", "A server listens on every network", "warning", "CWE-668", "Other computers can reach it. Use 127.0.0.1 unless that is meant."],
  ["test-switched-off", "A test is switched off", "warning", "", "A test that does not run shows nothing."],
  ["code-without-tests", "New code without a test", "note", "", "Nothing here would notice if it stopped working."],
] as const).map(([id, title, severity, control, why]) => ({ id, title, severity, control, why, origin: "built_in", on: true }));
const finding = (rule: string, path: string, line: number, excerpt: string): Finding => {
  const { id, title, severity, control, why } = RULES.find((one) => one.id === rule)!;
  return { rule: id, title, severity, control, why, path, line, excerpt };
};
let made = 0;
const review = (over: Partial<Review>): Review => ({
  id: `demo-${++made}`, project: "/home/you/lantern", name: "lantern", what: "commit", commit: "4f1c9a7be2d05c", title: "", ts: Date.now(),
  files: 1, added: 10, removed: 0, rules: RULES.length, findings: [], problems: [], reading: null, ...over,
});
const demo: View = {
  projects: ["/home/you/lantern"], why_none: null, problems: [], reading: [], rules: RULES,
  own_rules: '{\n  "version": 1,\n  "name": "My rules",\n  "rules": []\n}',
  reviews: [
    review({ what: "open", title: "Work that is not committed", ts: Date.now() - HOUR / 4, files: 3, added: 41, removed: 6, findings: [finding("sql-from-text", "src/people.py", 58, 'cursor.execute(f"select * from people where name={name}")')] }),
    review({ title: "Fetch the weather for the start page", ts: Date.now() - HOUR, files: 4, added: 126, removed: 12,
      findings: [finding("tls-check-off", "src/weather.py", 14, "requests.get(url, verify=False)"), finding("code-without-tests", "src/weather.py", 0, "118 new lines in 2 files")],
      reading: { state: "done", conversation: "demo", red: "claude", blue: "codex", ts: Date.now() - HOUR / 2, by_itself: true, cut: false, why: null, points: [
        { risk: "high", place: "src/weather.py:14", text: "Somebody on the same network can answer in place of the weather service, and the answer is put on the page.", verdict: "confirmed", answer: "Remove verify=False. The service has a valid certificate." },
        { risk: "low", place: "src/weather.py:31", text: "A slow answer holds up the start page.", verdict: "refuted", answer: "Line 14 has a time limit of 5 seconds." },
      ] } }),
    review({ commit: "91be03d2aa417e", title: "Tidy the settings page", ts: Date.now() - 20 * HOUR, files: 2, added: 18, removed: 30 }),
  ],
};
const copy = () => structuredClone(demo);

export const reviewView = command<{ conversation: string | null }, View>("change_review_view", copy);
export const reviewNow = command<{ conversation: string; what: "open" | "whole" }, Review[]>("change_review_now", ({ what }) => {
  const made = review({ what, title: what === "open" ? "Work that is not committed" : "The whole project", files: what === "open" ? 3 : 64, added: what === "open" ? 41 : 7_812, removed: 0,
    findings: what === "open" ? demo.reviews[0].findings : [finding("open-listener", "src/serve.py", 9, 'app.run(host="0.0.0.0")')] });
  demo.reviews = [made, ...demo.reviews.filter((one) => one.what !== what)];
  return [made];
});
export const setRule = command<{ id: string; on: boolean }, void>("change_review_rule", ({ id, on }) => { demo.rules = demo.rules.map((rule) => (rule.id === id ? { ...rule, on } : rule)); });
export const saveOwnRules = command<{ text: string }, void>("change_review_own_rules", ({ text }) => {
  try { JSON.parse(text); } catch { throw new Error("line 1: this is not a list of rules"); }
  demo.own_rules = text;
});
export const clearReviews = command<object, void>("change_review_clear", () => { demo.reviews = []; });
export const beginReading = command<{ id: string }, string>("review_readers_begin", () => { throw new Error("The demo does not ask any AI. In the app two AIs read the change."); });
export const stopReading = command<{ id: string }, void>("review_readers_stop", () => {});
