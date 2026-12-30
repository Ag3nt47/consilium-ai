import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";

const RatingsPanel = later(() => import("./RatingsPanel").then((module) => module.RatingsPanel));
const RateAnswer = later(() => import("./RateAnswer").then((module) => module.RateAnswer));

export default defineFeature({
  id: "private-ratings",
  title: "Private ratings",
  capabilities: [
    {
      id: "private_ratings", title: "Private ratings", pane: "council", needs: "", widens_ai: false,
      note: "Lets you say which answers were good. Keeps a yes or no, the AI and the kind of request on this computer, never the words.",
    },
  ],
  tiles: [
    {
      id: "private-ratings", station: "measure", order: 15, title: "Private ratings", keywords: "feedback thumbs up down like blind compare",
      capability: "private_ratings", panel: "private-ratings",
      note: "Lets you say which answers were good. Keeps a yes or no, the AI and the kind of request on this computer, never the words.",
    },
  ],
  panels: { "private-ratings": RatingsPanel },
  slots: { "composer-actions": [{ id: "rate-answer", label: "Rate", title: "", render: RateAnswer }] },
  demoOpen: { param: "ratings", panel: "private-ratings" },
});
