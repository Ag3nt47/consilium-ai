// Facts about each turn: the small worked example of a feature. Its switch and its log are the
// engine's (turn_facts.rs); here are its tile, its panel and what the browser demo shows of it.
import { later } from "../../later";
import { defineFeature } from "../registry";

const TurnFactsPanel = later(() => import("./TurnFactsPanel").then((module) => module.TurnFactsPanel));

export default defineFeature({
  id: "turn-facts",
  title: "Facts about each turn",
  // In the app the engine's own words count; the browser demo has no engine to ask.
  capabilities: [{
    id: "turn_facts", title: "Keep facts about each turn", pane: "council", needs: "", widens_ai: false,
    note: "Writes one short line for each answer and each stand-in to a log on this computer: which AI, how long the answer was, the tokens it used. Never what was asked or answered.",
  }],
  tiles: [{
    id: "turn-facts", station: "measure", order: 40, title: "Facts about each turn", keywords: "log telemetry measurements answers tokens stand in",
    capability: "turn_facts", panel: "turn-facts",
    note: "One short line for each answer in a log on this computer: which AI, how long the answer was, the tokens it used. Never what was asked or answered.",
  }],
  panels: { "turn-facts": TurnFactsPanel },
  demoOpen: { param: "turnfacts", panel: "turn-facts" },
});
