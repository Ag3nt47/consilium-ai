import type { AgentInfo, ArchivedModel, LocalPowerReport } from "./api";
import type { HarnessAdapter } from "./app-harness.mjs";
import { councilGroups } from "./council-groups.mjs";

export const HARNESS_KEY = "consilium.council-harnesses.v1";
export const DEFENSIVE_REVIEW = {
  id: "defensive-review", name: "Defensive Review",
  description: "Review supplied code, configuration or existing findings and suggest fixes.",
  example: "Paste the report, code or configuration to review. Remove sensitive information first.",
} as const;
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
  DEFENSIVE_REVIEW,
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

/** Archived and private models keep their own flows. Assignment never starts a provider. */
export function configuredHarnessPilots(agents: AgentInfo[], archives: ArchivedModel[]): AgentInfo[] {
  const { ordered, blueTeam } = councilGroups(agents, archives);
  return [...ordered, ...blueTeam].filter((agent) =>
    agent.member || agent.available || agent.custom || agent.local_power === "off" || agent.local_power === "starting");
}

export function configuredPilotBlocker(agent: AgentInfo, offHere: readonly string[], exhausted: boolean): string {
  if (!agent.member) return "Add the assigned AI to the Council before running.";
  if (offHere.includes(agent.id)) return "The assigned AI is switched off in this chat. Turn it back on in the Council.";
  if (exhausted) return "The assigned AI is out of usage. Choose another AI or wait for its usage to reset.";
  if (!agent.available && agent.local_power !== "off" && agent.local_power !== "starting") {
    return "The assigned AI is unavailable. Check its connection or sign-in in the Council.";
  }
  return "";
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
// every runner against the configured providers, including after a restart.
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
  if (runner?.local_power === "off" && (!runner.member || !runner.local_model)) {
    return "The assigned AI is switched off. Choose an available Council member.";
  }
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

/** A normal power request may ask the user once for permission to retry with low memory. */
export async function startHarnessPilot(id: string, conversation: string, force: boolean,
  powerOn: (id: string, force: boolean, conversation: string) => Promise<LocalPowerReport>,
  refreshPilots: () => Promise<void>): Promise<LocalPowerReport> {
  let result: LocalPowerReport;
  try {
    result = await powerOn(id, force, conversation);
  } finally {
    await refreshPilots();
  }
  if (result.id !== id) throw new Error("The power status belongs to a different AI.");
  if (result.state === "on" || (!force && result.state === "off" && result.short_by_mb != null)) return result;
  throw new Error(result.detail || "The local AI did not start.");
}

export function isReportReview(harness: Harness): boolean {
  return harness.id === DEFENSIVE_REVIEW.id;
}

export function harnessPrompt(harness: Harness, task: string, adapter?: HarnessAdapter): string {
  if (isReportReview(harness)) throw new Error("Use the separate evidence review.");
  if (!task.trim()) throw new Error("Provide a task to run.");
  if (harness.kind === "builtin") return `/switchblade ${task.trim()}`;
  const preset = PRESETS.find((p) => p.id === harness.id);
  const referenceNote = adapter?.found && adapter.command
    ? `Connected runnable adapter: ${adapter.command}${adapter.script ? ` (${adapter.script})` : ""}.${adapter.cautions?.length ? ` Cautions: ${adapter.cautions.join(" ")}` : ""} Run it in a command box if appropriate and verify the findings.`
    : `Use the ${harness.name} Red Team AI harness workflow for this task within the current project permissions and approval rules. If a matching local tool, CLI, or adapter is installed, drive it via a command box or report what is missing; otherwise carry out the workflow directly with your available tools and verify the findings.`;
  const instructions = harness.kind === "custom" ? harness.instructions : harness.kind === "app"
    ? `Use the ${harness.name} app harness in this project. Follow its adapter guidance and cautions. Show any script and expected output location, use a command box for the app, and verify the result. If the app or guidance is unavailable, report what is missing.`
    : harness.kind === "reference" ? referenceNote
    : preset && "instructions" in preset ? preset.instructions : undefined;
  if (!instructions) throw new Error("Provide a harness and a task to run.");
  return [`Run the ${harness.name} harness.`, instructions, `Task\n${task.trim()}`].join("\n\n");
}
