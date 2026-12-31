import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";
import { start } from "./start";

const PreflightPanel = later(() => import("./PreflightPanel").then((module) => module.PreflightPanel));

export default defineFeature({
  id: "preflight",
  title: "Checks after cloud work",
  capabilities: [
    {
      id: "cloud_preflight", title: "Check a cloud AI's work", pane: "council", needs: "", widens_ai: true,
      note: "After a cloud AI has worked in a project folder, runs the project's own checks and sends a failure back as often as you allow. It runs by itself only in chats with Auto-run on.",
    },
  ],
  tiles: [
    {
      id: "preflight", station: "build", order: 35, title: "Check a cloud AI's work", keywords: "tests lint types syntax retry budget preflight",
      capability: "cloud_preflight", panel: "preflight",
      note: "After a cloud AI has worked in a project folder, runs the project's own checks and sends a failure back as often as you allow. It runs by itself only in chats with Auto-run on.",
    },
  ],
  panels: { "preflight": PreflightPanel },
  start,
  demoOpen: { param: "preflight", panel: "preflight" },
});
