// Longer jobs in steps, done by one AI beside the conversations. The engine's half is workers.rs.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./workers.css";

const WorkersPanel = later(() => import("./WorkersPanel").then((module) => module.WorkersPanel));

export default defineFeature({
  id: "workers",
  title: "Workers",
  capabilities: [{
    id: "workers", title: "Workers for longer jobs",
    note: "An AI works through steps you wrote, beside your conversations, without asking in between. It reads the project folder, or edits files in it where you allow that. Codex can also run programs, held inside its own sandbox. A step that hangs is tried again up to three times. Claude Code and Codex keep the session of a job in their own folders on this computer.",
    pane: "council", needs: "A cloud AI that may read or edit your project folder", widens_ai: true,
  }],
  tiles: [{
    id: "workers", station: "direct", order: 60, title: "Workers", keywords: "background job steps persistent resume stall heartbeat warm session",
    capability: "workers", panel: "workers",
    note: "Give one AI a longer job in steps. It works beside your conversations, and survives a hang, a used-up plan and a restart.",
  }],
  panels: { "workers": WorkersPanel },
  demoOpen: { param: "workers", panel: "workers" },
});
