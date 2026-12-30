import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";
import { start } from "./start";

const MentorPanel = later(() => import("./MentorPanel").then((module) => module.MentorPanel));

export default defineFeature({
  id: "mentor",
  title: "Help from a mentor",
  capabilities: [
    {
      id: "mentor_reports", title: "Help from a mentor", pane: "council", needs: "", widens_ai: true,
      note: "When a model on this computer keeps failing the same check, puts together a short report without secrets and asks you whether the AI you chose may see it.",
    },
  ],
  tiles: [
    {
      id: "mentor", station: "local", order: 60, title: "Help from a mentor", keywords: "escalate stuck report redacted lesson repair",
      capability: "mentor_reports", panel: "mentor",
      note: "When a model on this computer keeps failing the same check, puts together a short report without secrets and asks you whether the AI you chose may see it.",
    },
  ],
  panels: { "mentor": MentorPanel },
  start,
  demoOpen: { param: "mentor", panel: "mentor" },
});
