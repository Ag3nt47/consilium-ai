// The project's architecture, its Git history and the council's debate, in three dimensions.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./space.css";

const SpacePanel = later(() => import("./SpacePanel").then((module) => module.SpacePanel));

export default defineFeature({
  id: "space",
  title: "3D view",
  tiles: [{
    id: "space", station: "know", order: 60, title: "3D view of the work", keywords: "architecture graph git history branches debate spatial vr ar headset three dimensions",
    panel: "space", openLabel: "Look",
    note: "The files and what uses what, every branch of the history, or who answered whom, to turn and walk around. A headset is offered when there is one.",
    state: ({ conversation, workspace }) => ({ kind: "ready", text: !conversation ? "Open a conversation" : workspace ? "Ready" : "Debate only: no project chosen" }),
  }],
  panels: { "space": SpacePanel },
  demoOpen: { param: "space", panel: "space" },
});
