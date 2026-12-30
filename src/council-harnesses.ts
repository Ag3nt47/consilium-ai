import type { AgentInfo, api } from "./api";
import type { HarnessAdapter } from "./app-harness.mjs";

export const HARNESS_KEY = "consilium.council-harnesses.v1";
export const PRESETS = [
  {
    id: "game", name: "Game Development",
    description: "Build a playable feature and check it in the project’s engine.",
    example: "Add a double jump with a short cooldown and test the landing reset.",
    instructions: "Identify the engine and existing gameplay code. Implement the requested feature within the current project permissions. Check the behavior in the engine or with focused tests where possible. Report changed files, what you tested, and how to playtest it. If you cannot edit, provide a concrete implementation plan instead.",
  },
  {
    id: "code", name: "Code Analysis",
    description: "Trace a code path and review it for bugs, regressions and test gaps.",
    example: "Trace the save and load flow. Where could a player lose progress?",
    instructions: "Review the requested code without changing files. Trace the relevant paths and check assumptions against the available source and tests. Rank findings by impact, cite files and lines, and give a reproduction or regression test for each. Separate verified behavior from open questions. If code is missing, ask for it.",
  },
] as const;

type Preset = typeof PRESETS[number];
export type Harness = { id: string; name: string; agent: string } & (
  | { kind: "builtin" }
  | { kind: "preset" }
  | { kind: "app" }
  | { kind: "reference" }
  | { kind: "custom"; instructions: string }
);

export const SUPER_HARNESS: Harness = { kind: "builtin", id: "super", name: "SwitchBlade", agent: "" };

/** The built-in ships with the app. Only an explicit pilot assignment needs storage. */
export function withBuiltIns(saved: Harness[]): Harness[] {
  const builtIn = saved.find((h) => h.id === SUPER_HARNESS.id) ?? SUPER_HARNESS;
  return [builtIn, ...saved.filter((h) => h.id !== SUPER_HARNESS.id)];
}

export function pilotsFor(harness: Harness, agents: AgentInfo[]): AgentInfo[] {
  return harness.kind === "builtin" ? agents.filter((a) => a.local_model) : agents;
}

/** Called only by the explicit local Run action. The new chat keeps its own project and
 * switches. The native harness command rechecks the pilot and ownership at dispatch. */
export async function runInNewLocalChat(
  service: Pick<typeof api, "getCouncil" | "create" | "switchedOff" | "runCouncilHarness">,
  source: string, agent: string, prompt: string, defaultProject: string | null, stillOpen: () => boolean,
): Promise<string> {
  if ((await service.getCouncil()).default_workspace !== defaultProject) {
    throw new Error("The default project changed. Check the project in Settings before starting.");
  }
  if (!stillOpen()) throw new Error("The conversation changed before the harness could start.");
  const chat = await service.create();
  if (!chat.id || chat.id === source || chat.mirrored_at != null || chat.workspace != null) {
    throw new Error("Couldn’t confirm a new local conversation.");
  }
  if ((await service.switchedOff(chat.id)).includes(agent)) {
    throw new Error("The selected pilot is switched off in the new chat.");
  }
  if (!stillOpen()) throw new Error("The conversation changed before the harness could start.");
  await service.runCouncilHarness(chat.id, agent, prompt);
  return chat.id;
}

export function presetHarness(preset: Preset): Harness {
  return { kind: "preset", id: preset.id, name: preset.name, agent: "" };
}

export function appHarness(adapter: HarnessAdapter): Harness {
  return { kind: "app", id: `app:${adapter.source}:${adapter.id}`, name: adapter.name, agent: "" };
}

// Red Team AI catalogue harnesses run through their assigned pilot just like other harnesses.
export const references: Harness[] = [
  { kind: "reference", id: "reference:artex", name: "Artex", agent: "" },
  { kind: "reference", id: "reference:strix", name: "Strix", agent: "" },
  { kind: "reference", id: "reference:decepticon", name: "Decepticon", agent: "" },
  { kind: "reference", id: "reference:pent-agi", name: "Pent-AGI", agent: "" },
];

/** One stable row per harness across Add, Settings and the Council flyout. */
export function assignPilot(saved: Harness[], harness: Harness, agent: string): Harness[] {
  const index = saved.findIndex((item) => item.id === harness.id);
  const next = { ...harness, agent };
  if (index < 0) return [...saved, next];
  return saved.map((item, i) => i === index ? next : item);
}

// Save references to apps, never command lines, detected paths or one-off tasks. Re-resolve
// every runner against this chat's ready members, including after a restart.
export function readHarnesses(read = () => localStorage.getItem(HARNESS_KEY)): Harness[] {
  try {
    const data: unknown = JSON.parse(read() ?? "[]");
    if (!Array.isArray(data)) return [];
    const saved = new Map<string, Harness>();
    for (const item of data) {
      if (!item || typeof item.id !== "string" || saved.has(item.id)) continue;
      const agent = typeof item.agent === "string" ? item.agent : "";
      const preset = PRESETS.find((p) => p.id === item.id);
      if (item.kind === "builtin" && item.id === SUPER_HARNESS.id) {
        saved.set(item.id, { ...SUPER_HARNESS, agent });
      } else if (item.kind === "preset" && preset) {
        saved.set(item.id, { ...presetHarness(preset), agent });
      } else if (item.kind === "reference") {
        const card = references.find((ref) => ref.id === item.id);
        if (card) saved.set(item.id, { ...card, agent });
      } else if (typeof item.name === "string" && item.name.trim() && item.name.length <= 128) {
        const base = { id: item.id, name: item.name.trim(), agent };
        if (item.kind === "app" && /^app:(built-in|own):[a-z0-9][a-z0-9-]{0,31}$/.test(item.id)) {
          saved.set(item.id, { ...base, kind: "app" });
        } else if (item.kind === "custom" && /^custom:[a-z0-9-]{1,64}$/.test(item.id) && item.name.length <= 80 &&
          typeof item.instructions === "string" && item.instructions.trim() && item.instructions.length <= 8000) {
          saved.set(item.id, { ...base, kind: "custom", instructions: item.instructions.trim() });
        }
      }
    }
    return [...saved.values()];
  } catch {
    return [];
  }
}

export function nameTaken(name: string, saved: Harness[], editing: string, adapters: HarnessAdapter[] = []): boolean {
  const matches = (item: { name: string }) => item.name.toLowerCase() === name.trim().toLowerCase();
  return matches(SUPER_HARNESS) || PRESETS.some(matches) || references.some(matches) || adapters.some(matches) || saved.some((h) => h.id !== editing && matches(h));
}

export function harnessBlocker(harness: Harness, runner: AgentInfo | undefined, workspace: string | null,
  adapters: HarnessAdapter[] | undefined): string {
  if (harness.kind === "builtin" && !runner?.local_model) return "Choose a ready local AI to run SwitchBlade.";
  if (runner?.local_power === "off") return "The assigned local AI is switched off. Turn it on in the Council before running.";
  if (runner?.local_power === "starting") return "The assigned local AI is still starting.";
  if (harness.kind === "app") {
    if (!adapters) return "Waiting for the app list.";
    const match = adapters.find((a) => appHarness(a).id === harness.id && a.name === harness.name);
    if (!match) return "This adapter is no longer available. Check it in Settings and refresh the app list.";
    if (!match.command) return "This adapter describes the app but has no command to run.";
    if (!match.found) return "App not found on this computer. Refresh apps after installing it.";
    if (!workspace) return "Choose a project folder in this chat before running an app.";
    if (runner && !["edit", "own", "unrestricted"].includes(runner.access)) {
      return "This app needs an AI with Edit project access or higher.";
    }
  }
  return harness.agent && runner?.id !== harness.agent ? "The assigned AI is unavailable in this chat. Choose another AI or turn it back on." : "";
}

export function harnessPrompt(harness: Harness, task: string, adapter?: HarnessAdapter): string {
  if (!task.trim()) throw new Error("Provide a task to run.");
  if (harness.kind === "builtin") return `/switchblade ${task.trim()}`;
  const referenceNote = adapter?.found && adapter.command
    ? `Connected runnable adapter: ${adapter.command}${adapter.script ? ` (${adapter.script})` : ""}.${adapter.cautions?.length ? ` Cautions: ${adapter.cautions.join(" ")}` : ""} Run it in a command box if appropriate and verify the findings.`
    : `Use the ${harness.name} Red Team AI harness workflow for this task within the current project permissions and approval rules. If a matching local tool, CLI, or adapter is installed, drive it via a command box or report what is missing; otherwise carry out the workflow directly with your available tools and verify the findings.`;
  const instructions = harness.kind === "custom" ? harness.instructions : harness.kind === "app"
    ? `Use the ${harness.name} app harness in this project. Follow its adapter guidance and cautions. Show any script and expected output location, use a command box for the app, and verify the result. If the app or guidance is unavailable, report what is missing.`
    : harness.kind === "reference" ? referenceNote
    : PRESETS.find((preset) => preset.id === harness.id)?.instructions;
  if (!instructions) throw new Error("Provide a harness and a task to run.");
  return [`Run the ${harness.name} harness.`, instructions, `Task\n${task.trim()}`].join("\n\n");
}
