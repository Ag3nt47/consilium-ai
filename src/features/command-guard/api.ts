import { command } from "../backend";
import type { Program } from "./words.mjs";

export interface Refusal { ts: number; conversation: string; agent: string; why: string; part: string; at: "hook" | "stream" | "box"; reference?: string }
export interface GuardView { programs: Program[]; refused: Refusal[] }
export interface Finding { level: "look" | "stop"; why: string; part: string }

// Invented for the browser demo, which has no engine and runs nothing.
const HOUR = 3_600_000;
let demoRefused: Refusal[] = [
  { ts: Date.now() - 0.4 * HOUR, conversation: "demo", agent: "claude", at: "hook", why: "it deletes a folder whose name is only known when it runs, and an empty name would make it far more", part: "rm -rf \"$BUILD_DIR/\"" },
  { ts: Date.now() - 3 * HOUR, conversation: "demo", agent: "gpt", at: "hook", why: "it throws away uncommitted work (git reset --hard)", part: "git reset --hard origin/main" },
  { ts: Date.now() - 26 * HOUR, conversation: "demo", agent: "gemini", at: "stream", why: "it deletes the project's Git history", part: "rm -rf .git" },
];
const DEMO_JUDGED: [RegExp, Finding["level"], string][] = [
  [/rm\s+-\w*r\w*\s+(~|\/|\$HOME)/, "stop", "it deletes your home folder or one of its main folders"],
  [/git\s+reset\s+--hard/, "stop", "it throws away uncommitted work (git reset --hard)"],
  [/\brm\b/, "look", "it deletes files or folders"],
];

export const guardView = command<object, GuardView>("command_guard_view", () => ({
  programs: [
    { name: "Claude Code", installed: true, how: "before", asked: Date.now() - 0.4 * HOUR },
    { name: "Codex", installed: true, how: "before", asked: null },
    { name: "Antigravity", installed: true, how: "starting", asked: null },
    { name: "Gemini CLI", installed: false, how: "none", asked: null },
  ],
  refused: demoRefused,
}));
/** What the judge says to a command. Nothing is run. */
export const tryCommand = command<{ conversation: string | null; code: string }, Finding | null>("command_guard_try", ({ code }) => {
  const hit = DEMO_JUDGED.find(([pattern]) => pattern.test(code));
  return hit ? { level: hit[1], why: hit[2], part: code.trim().slice(0, 160) } : null;
});
export const clearRefused = command<object, void>("command_guard_clear", () => { demoRefused = []; });
