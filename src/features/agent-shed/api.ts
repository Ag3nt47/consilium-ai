import { command } from "../backend";

export interface Blueprint { role: string; model_tier: string; system_prompt: string; tool_allowlist: string[]; voice_id: string; stereo_pan: number; memory_scopes: string[] }
export interface Kept { purpose: string; origin: string; retired: boolean; versions: { version: number; at: number; blueprint: Blueprint }[] }
export interface ShedView { agents: Kept[]; purged: { role: string; versions: number; at: number }[]; built_in: Blueprint[] }
export interface Draft { role: string; purpose: string; instructions: string; tier: string; tools: string[]; memory: string[] }
export type Step = "create" | "update" | "retire" | "restore" | "purge";

const DAY = 86_400_000;
const print = (role: string, system_prompt: string, model_tier = "balanced", tool_allowlist = ["read"], memory_scopes = ["project"]): Blueprint => ({ role, system_prompt, model_tier, tool_allowlist, memory_scopes, voice_id: "", stereo_pan: 0 });
const DEMO: ShedView = {
  agents: [
    { purpose: "Finds the first real error in a long log", origin: "claude", retired: false, versions: [
      { version: 1, at: Date.now() - 12 * DAY, blueprint: print("Log Reader", "Read the log from the top. Name the first error and what came before it.", "fast") },
      { version: 2, at: Date.now() - 3 * DAY, blueprint: print("Log Reader", "Read the log from the top.\nName the first error, the line it stands on and what came before it.\nSay so when there is none.", "fast") }] },
    { purpose: "Turns merged changes into release notes", origin: "you", retired: true, versions: [{ version: 1, at: Date.now() - 30 * DAY, blueprint: print("Release Notes Writer", "Write one line for each change a user can notice.") }] },
  ],
  purged: [{ role: "Banner Maker", versions: 3, at: Date.now() - 20 * DAY }],
  built_in: [print("Architect", "Inspect the existing architecture and propose practical changes.", "frontier"), print("Reviewer", "Review the proposed change against the request.", "fast")],
};

export const shedView = command<object, ShedView>("agent_shed_view", () => DEMO);
export const askStep = command<{ conversation: string; step: Step; role: string; draft: Draft | null }, string>("agent_shed_ask", () => {
  throw new Error("The browser demo changes no agents. In the app this puts a card in the chat, and your answer there does it.");
});
