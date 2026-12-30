import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";

const RoundsPanel = later(() => import("./RoundsPanel").then((module) => module.RoundsPanel));
const RoundsButton = later(() => import("./RoundsButton").then((module) => module.RoundsButton));

export default defineFeature({
  id: "council-rounds",
  title: "Ideas and ways to share the work",
  capabilities: [
    {
      id: "ideation_rounds", title: "Rounds of ideas", pane: "council", needs: "", widens_ai: false,
      note: "Lets you ask the council for ideas about one topic: everyone writes ideas alone, everyone votes, and Consilium counts the votes.",
    },
    {
      id: "swarm_presets", title: "Ways to share the work", pane: "council", needs: "", widens_ai: false,
      note: "Lets you set a chat to offline only, to a local draft that one cloud AI checks, or to a vote on which answer is right.",
    },
  ],
  tiles: [
    {
      id: "ideation-rounds", station: "direct", order: 42, title: "Rounds of ideas", keywords: "brainstorm vote ideation",
      capability: "ideation_rounds", panel: "council-rounds",
      note: "Lets you ask the council for ideas about one topic: everyone writes ideas alone, everyone votes, and Consilium counts the votes.",
    },
    {
      id: "swarm-presets", station: "direct", order: 44, title: "Ways to share the work", keywords: "offline only draft audit consensus vote preset",
      capability: "swarm_presets", panel: "council-rounds",
      note: "Lets you set a chat to offline only, to a local draft that one cloud AI checks, or to a vote on which answer is right.",
    },
  ],
  panels: { "council-rounds": RoundsPanel },
  slots: { "composer-actions": [{ id: "council-rounds", label: "Rounds", title: "", render: RoundsButton }] },
  demoOpen: { param: "rounds", panel: "council-rounds" },
});
