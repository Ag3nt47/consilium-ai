import { command } from "../backend";

export interface Counts {
  answers: number; errors: number; counted: number; read: number; written: number; cached: number; rate: number | null;
  commands: number; failed_commands: number; repeated_commands: number; checks_passed: number; checks_failed: number;
}
export interface Shown { agent: string; local: boolean; record: Counts; findings: string[]; ratings: { good: number; of: number }; sent: [number, number] | null }
export interface View { ts: number; days: number; least: number; agents: Shown[] }

// Invented for the browser demo.
const demo: View = {
  ts: Date.now() - 200_000, days: 30, least: 10,
  agents: [
    { agent: "claude", local: false, findings: [], ratings: { good: 10, of: 13 }, sent: [41_200, 18_400], record: { answers: 214, errors: 3, counted: 214, read: 3_910_000, written: 168_000, cached: 2_650_000, rate: null, commands: 61, failed_commands: 5, repeated_commands: 1, checks_passed: 18, checks_failed: 3 } },
    { agent: "gpt", local: false, findings: ["38% of your commands failed. Check paths, names and the system's own syntax before you offer one.", "4 times you ran a command again that had just worked. Read its result first."], ratings: { good: 12, of: 17 }, sent: [40_900, 17_100], record: { answers: 187, errors: 9, counted: 187, read: 3_120_000, written: 121_000, cached: 410_000, rate: null, commands: 48, failed_commands: 18, repeated_commands: 4, checks_passed: 0, checks_failed: 0 } },
  ],
};
export const profiles = command<object, View>("self_profile_view", () => demo);
