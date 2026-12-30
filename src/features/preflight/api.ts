import { command } from "../backend";

export interface Rules { tries: number; tokens: number | null }
export interface Report { ts: number; conversation: string; agent: string; outcome: "passed" | "sent_back" | "gave_up" | "nothing"; checks: string[]; skipped: string[]; evidence: string; took_ms: number }
export interface View { rules: Rules; checks: string[]; has_folder: boolean; auto_run: boolean; running: boolean; results: Report[] }

// Invented for the browser demo.
const demo: View = {
  rules: { tries: 2, tokens: null }, checks: ["cheat-check", "file-check", "npm run --silent typecheck", "npm test --silent"], has_folder: true, auto_run: true, running: false,
  results: [
    { ts: Date.now() - 300_000, conversation: "demo", agent: "claude", outcome: "passed", checks: ["cheat-check", "file-check", "npm run --silent typecheck", "npm test --silent"], skipped: [], evidence: "", took_ms: 41_000 },
    { ts: Date.now() - 420_000, conversation: "demo", agent: "claude", outcome: "sent_back", checks: ["npm test --silent"], skipped: [], evidence: "AssertionError: expected 6, got 7\n    at table.test.mjs:41", took_ms: 38_000 },
  ],
};
export const preflightView = command<{ conversation: string | null }, View>("preflight_view", () => ({ ...demo }));
export const saveRules = command<{ rules: Rules }, void>("preflight_rules", ({ rules }) => { demo.rules = rules; });
export const runChecks = command<{ conversation: string; checks: string[] }, void>("preflight_run", () => { throw new Error("The demo runs no commands. In the app the checks start here."); });
