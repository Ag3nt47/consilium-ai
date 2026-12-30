// How well an AI hands work over, on four fixed situations (handoff_check.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./handoff-check.css";

const HandoffCheckPanel = later(() => import("./HandoffCheckPanel").then((module) => module.HandoffCheckPanel));

export default defineFeature({
  id: "handoff-check",
  title: "Hand-off check",
  capabilities: [{
    id: "handoff_check",
    title: "Measure how AIs hand work over",
    note: "Asks one AI four fixed, made-up questions and counts what can be counted: whether the next AI could read the answer, whether it went to the right one, and how long it is. You approve every round. Nothing of your project is sent.",
    pane: "council",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "handoff-check", station: "measure", order: 58, title: "Hand-off check", keywords: "handoff concise compact routing task board fixtures",
    capability: "handoff_check", panel: "handoff-check",
    note: "Shows which AI leaves work so that the next one can go on with it.",
  }],
  panels: { "handoff-check": HandoffCheckPanel },
  demoOpen: { param: "handoffs", panel: "handoff-check" },
});
