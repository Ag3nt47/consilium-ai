// What Consilium could already do, as tiles of the Control Room. Each one shows what the window
// knows about it and opens the same place its button or command always did.
import { later } from "../../later";
import type { Council } from "../../api";
import { defineFeature, type FeatureContext, type SettingsPane, type TileState } from "../registry";

const ProjectMemory = later(() => import("./ProjectMemory").then((module) => module.ProjectMemory));

const run = (command: string) => (ctx: FeatureContext) => ctx.run(command);
const settings = (pane: SettingsPane) => (ctx: FeatureContext) => ctx.openSettings(pane);
/** A setting of the engine as a state. `usual` is what it is when the engine does not say. */
const setting = (field: { [Key in keyof Council]-?: NonNullable<Council[Key]> extends boolean ? Key : never }[keyof Council], usual: boolean, on?: string) =>
  (ctx: FeatureContext): TileState => ((ctx.council?.[field] ?? usual) ? { kind: "on", text: on } : { kind: "off" });
const plural = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;
const ACCESS = { chat: "Chat only", read: "Read files", edit: "Edit project", own: "Full in its folder", unrestricted: "Full capacity" } as const;
const local = (ctx: FeatureContext) => ctx.agents.filter((agent) => agent.local_power || agent.local_model);
const THEMES: Record<string, string> = { glass: "GlassOS", retro84: "Retro ’84", netrunner: "Netrunner" };

export default defineFeature({
  id: "core",
  title: "Consilium",
  order: 10,
  panels: { "project-memory": ProjectMemory },
  settings: [{ pane: "access", render: ({ ctx }) => <button type="button" className="btn" onClick={() => ctx.open("project-memory")}>View and edit project memory</button> }],
  demoOpen: { param: "project-memory", panel: "project-memory" },
  tiles: [
    // Direct
    { id: "waiting", station: "direct", order: 10, title: "Waiting for you", keywords: "requests approvals inbox questions allow deny",
      note: "Every request, command and tool call that waits for your answer, in all conversations.", open: run("waiting"),
      state: ({ facts }) => (facts.waiting ? { kind: "needs", text: `${facts.waiting} for you` } : { kind: "ready", text: "Nothing waits" }) },
    { id: "mission", station: "direct", order: 20, title: "Mission", keywords: "job goal report undo conditions",
      note: "Give the council one job with a checked end. It works until the conditions are proved, then reports, and its files can be put back.", open: run("mission"),
      state: ({ facts, conversation }) => (facts.mission ? { kind: "working", text: facts.mission } : { kind: "ready", text: conversation ? "No job set" : "Open a conversation" }) },
    { id: "night-shift", station: "direct", order: 30, title: "Night Shift", keywords: "jobs away overnight queue unattended",
      note: "A list of jobs the council does while you are away. Each one is checked, reviewed and kept on a branch until you merge it.", open: run("night-shift"),
      state: ({ facts }) => (facts.nightRunning ? { kind: "working", text: facts.night ?? "At work" } : facts.night?.includes("for you") ? { kind: "needs", text: facts.night }
        : { kind: "ready", text: facts.night ?? "Resting" }) },
    { id: "discuss", station: "direct", order: 40, title: "Discuss mode", keywords: "debate rounds consensus devil's advocate", leaves: true,
      note: "The AIs answer each other for several rounds, with one of them arguing against, instead of each answering you once.", open: run("discuss"), openLabel: "Switch",
      state: ({ facts }) => ({ kind: facts.discuss ? "on" : "off" }) },
    { id: "status", station: "direct", order: 50, title: "Council status", keywords: "report progress blockers next", leaves: true,
      note: "Asks every AI for a short report: what is done, what it is doing, what blocks it and what comes next.", open: run("status"), openLabel: "Ask everyone",
      state: ({ busy }) => (busy ? { kind: "working", text: "Answering now" } : null) },
    { id: "agent-roster", station: "direct", order: 60, title: "Agent Roster", keywords: "specialists roles reviewer delegate",
      note: "Specialists a council member can hand part of its work to, such as a reviewer or a tester.", open: run("agent-roster") },
    // Know
    { id: "search", station: "know", order: 10, title: "Search conversations", keywords: "find message history",
      note: "Finds a message in any conversation, by its words.", open: run("search"), leaves: true },
    { id: "meaning-search", station: "know", order: 20, title: "Search by meaning", keywords: "semantic vector embeddings similar",
      note: "Also finds messages that say the same thing in other words, with a small model on this computer.", open: settings("access"), openLabel: "Settings", state: setting("meaning_search", false) },
    { id: "project-memory", station: "know", order: 30, title: "Project memory", keywords: "remember notes facts shared",
      note: "Review the project brief, technical notes, current work and decisions. Manage AI access in Settings.", panel: "project-memory", openLabel: "View and edit", state: setting("project_memory", true) },
    { id: "council-memory", station: "know", order: 40, title: "Council memory", keywords: "remember preferences shared text",
      note: "What every AI is told in every conversation. You write it, and may let them suggest lines.", open: settings("council"), openLabel: "Edit" },
    { id: "rule-books", station: "know", order: 50, title: "Rule books", keywords: "standards rules coding git ci security",
      note: "The standards your AIs work to. Read, change, add or switch off any of them.", open: run("rule-books") },
    // Build
    { id: "workspace", station: "build", order: 10, title: "Workspace", keywords: "files editor preview web page window", leaves: true,
      note: "Files, web pages, maps and windows the AIs build, beside the chat.", open: run("workspace"), openLabel: "Show or hide",
      state: ({ facts, conversation }) => (facts.workspaceOpen ? { kind: "on", text: "Open" } : { kind: "ready", text: conversation ? "Closed" : "Open a conversation" }) },
    { id: "branches", station: "build", order: 20, title: "Branches and worktrees", keywords: "git merge isolate copies review", leaves: true,
      note: "Separate copies in which the AIs work, to read, merge or discard.", open: run("branches"),
      state: ({ council }) => (council?.isolate_agents ? { kind: "on", text: "Each AI has its own" } : { kind: "ready", text: "Shared folder" }) },
    { id: "local-checks", station: "build", order: 30, title: "Checks after local work", keywords: "test build verify proof",
      note: "Consilium runs the project's own checks when a local AI says its work is finished.", open: settings("access"), openLabel: "Settings", state: setting("local_checks", true) },
    { id: "repo", station: "build", order: 40, title: "Inspect a repository", keywords: "github clone licence languages risks", leaves: true,
      note: "Makes a sandboxed copy of a GitHub repository, runs none of its code, and reports what is in it.", open: run("repo"), openLabel: "Inspect" },
    { id: "modules", station: "build", order: 50, title: "Modules", keywords: "workflows packages optional plugins", note: "Optional workflows you installed, run through the council.", open: run("modules") },
    { id: "harnesses", station: "build", order: 60, title: "Harnesses", keywords: "switchblade pilot cli", note: "Programs that drive a model through longer coding work, and the AI that pilots each.", open: run("harnesses"),
      state: ({ council }) => ((council?.super_harness ?? true) ? { kind: "on", text: "SwitchBlade on" } : { kind: "off", text: "SwitchBlade off" }) },
    { id: "tools", station: "build", order: 70, title: "Tools and MCP servers", keywords: "mcp server environment skills terminal cad app harness", note: "What the AIs can call: MCP servers, offline skills, app tools and the terminal command.", open: settings("tools"), openLabel: "Settings" },
    // Guard
    { id: "access", station: "guard", order: 10, title: "AI permissions", keywords: "access rights files edit read full capacity",
      note: "What each AI may do with your files, and the usual access for a new one.", open: settings("access"), openLabel: "Settings",
      state: ({ council }) => (council ? { kind: council.default_access === "unrestricted" ? "needs" : "ready", text: ACCESS[council.default_access] } : null) },
    { id: "auto-run", station: "guard", order: 20, title: "Auto-run", keywords: "approve automatically commands without asking",
      note: "Commands from Full-capacity AIs run without asking you. Administrator commands and installs still wait.", open: settings("access"), openLabel: "Settings",
      state: ({ facts }) => (facts.autoRun ? { kind: "on", text: "Runs without asking" } : { kind: "off", text: "Asks every time" }) },
    { id: "audit", station: "guard", order: 30, title: "Audit log", keywords: "history record approvals errors", leaves: true, note: "Every approval, request, update, council change and error, newest first.", open: run("audit") },
    // Local
    { id: "local-ais", station: "local", order: 10, title: "Local AIs", keywords: "ollama models offline private favourite",
      note: "The models on this computer: which one comes first, what fits in memory, and how each has done.", open: run("local-ais"),
      state: (ctx) => { const on = local(ctx).filter((agent) => agent.local_power === "on").length, all = local(ctx).length;
        return on ? { kind: "on", text: `${on} of ${all} on` } : { kind: "off", text: all ? `${plural(all, "model")}, all off` : "None installed" }; } },
    { id: "local-backup", station: "local", order: 20, title: "Local backup", keywords: "fallback usage limit offline stand in",
      note: "A local AI stands in when the cloud AIs have run out of usage.", open: run("local-ais"), openLabel: "Settings", state: setting("auto_local_backup", true) },
    { id: "local-thinking", station: "local", order: 30, title: "Local thinking", keywords: "reasoning think before answer", note: "Local models that can think do so before they answer. It takes longer and gets more right.", open: settings("access"), openLabel: "Settings", state: setting("local_thinking", true) },
    { id: "model-packs", station: "local", order: 40, title: "Model packs and training", keywords: "adapters fine tune traces offline", note: "Adapters for local models, and the examples you allow them to learn from.", open: settings("model-packs"), openLabel: "Settings",
      state: ({ council }) => (council?.handover_log ? { kind: "on", text: "Collecting examples" } : null) },
    // Reach
    { id: "linked-computers", station: "reach", order: 10, title: "Linked computers", keywords: "sync pair mac windows lan peer mesh",
      note: "Your other computers share conversations and lend their AIs over your own network.", open: settings("connections"), openLabel: "Settings",
      state: ({ facts }) => (!facts.linkOn ? { kind: "off" } : facts.linkConnected ? { kind: "on", text: `${facts.linkConnected} of ${facts.linkPaired} connected` }
        : { kind: "on", text: facts.linkPaired ? "None answers now" : "None paired yet" }) },
    { id: "messaging", station: "reach", order: 20, title: "Phone messages", keywords: "signal phone chat", note: "Talk to the council and answer its requests from Signal on your phone.", open: settings("connections"), openLabel: "Settings" },
    { id: "voice", station: "reach", order: 30, title: "Voices", keywords: "speech speak microphone audio packs", note: "How each AI sounds, and the voice engines kept on this computer.", open: settings("voice-packs"), openLabel: "Settings" },
    // Measure
    { id: "catch-up", station: "measure", order: 10, title: "Catch me up", keywords: "briefing summary away finished", note: "What finished, failed and changed in the last day, read from saved records without asking an AI.", open: run("catch-up"),
      state: ({ facts }) => (facts.catchUp ? { kind: "ready", text: "News since you left" } : null) },
    { id: "usage", station: "measure", order: 20, title: "Token usage", keywords: "cost limits quota spend figures", note: "What this conversation and today have used, by AI, with the figures of how each AI did.", open: run("usage") },
    { id: "self-check", station: "measure", order: 30, title: "Self-check", keywords: "probe test models health", leaves: true, note: "Asks every AI of the council one short question to see that it answers.", open: run("self-check"), openLabel: "Run" },
    // App
    { id: "updates", station: "app", order: 10, title: "Updates", keywords: "version release install github", note: "Which repository updates come from, and whether they install by themselves.", open: settings("application"), openLabel: "Settings",
      state: ({ facts }) => (facts.update ? { kind: "needs", text: `${facts.update} is out` } : { kind: "ready", text: "Nothing new" }) },
    { id: "appearance", station: "app", order: 20, title: "Appearance", keywords: "theme wallpaper effects glass retro netrunner", note: "The theme, its effects, the backdrop and the daily wallpaper.", open: settings("appearance"), openLabel: "Settings",
      state: ({ facts }) => ({ kind: "ready", text: THEMES[facts.theme] ?? "Theme" }) },
    { id: "manage-ais", station: "app", order: 30, title: "Council members", keywords: "add remove ai provider key sign in", note: "Add an AI, sign it in or take it out of the council.", open: run("manage-ais"), openLabel: "Add or remove",
      state: ({ members }) => ({ kind: "ready", text: plural(members.length, "member") }) },
  ],
});
