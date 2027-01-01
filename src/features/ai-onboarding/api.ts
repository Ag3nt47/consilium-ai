import { command } from "../backend";
import type { Selection, SkillChange } from "./skill-choice.mjs";

export interface Check { id: string; ok: boolean; detail: string; ms: number }
export interface Profile { agent: string; at: number; model: string; checks: Check[]; stopped: string | null; holds: number; briefing: boolean }
export interface Row { id: string; name: string; local: boolean; waiting: boolean; asking: boolean; hindered: string | null; changed: boolean; profile: Profile | null; skills: Selection | null; skill_error?: string | null }

const seen = (agent: string, holds: number, checks: Check[]): Profile => ({ agent, at: Date.now() - 5_400_000, model: "", checks, stopped: null, holds, briefing: true });
let rows: Row[] = [
  { id: "claude", name: "Claude", skills: null, local: false, waiting: false, asking: false, hindered: null, changed: false, profile: seen("claude", 24_000, [
    { id: "instructions", ok: true, detail: "It kept to its instructions and to the exact form.", ms: 2_100 }, { id: "commands", ok: true, detail: "It writes commands so that Consilium can offer them.", ms: 1_900 }, { id: "long", ok: true, detail: "It found both marks in a text of 24000 characters.", ms: 3_400 }]) },
  { id: "local-demo", name: "A local model", skills: null, local: true, waiting: false, asking: false, hindered: null, changed: true, profile: seen("local-demo", 3_000, [
    { id: "instructions", ok: true, detail: "It kept to its instructions and to the exact form.", ms: 5_200 }, { id: "commands", ok: false, detail: "It did not write the command in a bash or powershell fence.", ms: 6_100 },
    { id: "long", ok: false, detail: "It lost the beginning of a text of 9000 characters.", ms: 14_800 }, { id: "long", ok: true, detail: "It found both marks in a text of 3000 characters.", ms: 7_000 }]) },
  { id: "gemini", name: "Gemini", skills: null, local: false, waiting: true, asking: false, hindered: null, changed: false, profile: null },
  { id: "grok", name: "Grok", skills: null, local: false, waiting: false, asking: false, hindered: "Grok is at its usage limit. Try again when it is back.", changed: false, profile: null },
];
export const onboardingRows = command<object, Row[]>("ai_onboarding_view", () => rows);
export const startOnboarding = command<{ agent: string }, Profile>("ai_onboarding_start", () => { throw new Error("The browser demo has no AI to ask. The results above are made up to show the page."); });
type Change = SkillChange | { agent: string; act: "briefing" | "skip" | "forget"; on?: boolean };
export const changeOnboarding = command<Change, void>("ai_onboarding_change", (change) => {
  rows = rows.map((row) => {
    if (row.id !== change.agent) return row;
    switch (change.act) {
      case "skills": return { ...row, skills: change.skills };
      case "reset-skills": return { ...row, skills: null };
      case "skip": return { ...row, waiting: false };
      case "forget": return { ...row, profile: null };
      case "briefing": return { ...row, profile: row.profile && { ...row.profile, briefing: change.on ?? true } };
    }
  });
});
