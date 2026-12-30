import { command } from "../backend";

export type Stage = "ready" | "asked" | "refused" | "sent" | "answered" | "failed" | "closed";
export interface Case { id: string; ts: number; conversation: string; agent: string; mentor: string; check: string; report: string; stage: Stage; mentor_conversation: string | null; answer: string }
export interface Lesson { id: string; ts: number; check: string; text: string }
export interface Rules { after: number; mentor: string | null }
export interface View { rules: Rules; cases: Case[]; lessons: Lesson[] }

// Invented for the browser demo.
const demo: View = {
  rules: { after: 3, mentor: "claude" },
  cases: [{
    id: "one", ts: Date.now() - 600_000, conversation: "demo", agent: "llama", mentor: "claude", check: "npm test --silent", stage: "answered", mentor_conversation: "demo-2",
    report: "the check \"npm test --silent\" failed 3 times in a row with: AssertionError: expected width 6, got 7 / at table.test.mjs:41 — last tried: sed -i s/width/size/ src/table.mjs",
    answer: "The width counts the separator twice: once in the cell and once in the join. Take it out of the cell. Next time compare the sum of the cells with the length of the line.",
  }],
  lessons: [{ id: "l1", ts: Date.now() - 90_000_000, check: "npx tsc --noEmit", text: "An optional field must be checked before it is read. Test for undefined first, do not add an exclamation mark." }],
};
export const mentorView = command<object, View>("mentor_view", () => ({ ...demo }));
export const saveRules = command<{ rules: Rules }, void>("mentor_rules", ({ rules }) => { demo.rules = rules; });
export const settle = command<{ id: string; action: "keep" | "pass" | "close"; text: string | null }, void>("mentor_settle", ({ id, action, text }) => {
  if (action === "pass") throw new Error("The demo has no AI to ask. In the app the advice goes back to the model.");
  const one = demo.cases.find((item) => item.id === id);
  if (action === "keep" && one && text) demo.lessons = [{ id: `l${Date.now()}`, ts: Date.now(), check: one.check, text }, ...demo.lessons];
  demo.cases = demo.cases.map((item) => (item.id === id ? { ...item, stage: "closed" } : item));
});
export const forget = command<{ lesson: string }, void>("mentor_forget", ({ lesson }) => { demo.lessons = demo.lessons.filter((one) => one.id !== lesson); });
