// Commands judged before they run. The judge, its hook and its list are the engine's
// (src-tauri/src/command_guard); here are the tile, the panel and what the browser demo shows.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./command-guard.css";

const CommandGuardPanel = later(() => import("./CommandGuardPanel").then((module) => module.CommandGuardPanel));

export default defineFeature({
  id: "command-guard",
  title: "Command judge",
  capabilities: [{
    id: "command_guard", title: "Judge every command before it runs", pane: "access", needs: "", widens_ai: false,
    note: "Reads each command an AI wants to run the way the shell would, and refuses one that would destroy your files, the project, its history or the system before it starts. The AI is told why and goes on. A command box that would do such damage waits for you, and asks once more.",
  }],
  tiles: [{
    id: "command-guard", station: "guard", order: 30, title: "Command judge", keywords: "destructive rm delete format sanitizer shell safety refuse block hook",
    capability: "command_guard", panel: "command-guard",
    note: "Reads each command before it runs and refuses one that would destroy your files, the project or the system.",
  }],
  panels: { "command-guard": CommandGuardPanel },
  demoOpen: { param: "commandguard", panel: "command-guard" },
});
