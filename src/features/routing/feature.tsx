import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";

const RoutingPanel = later(() => import("./RoutingPanel").then((module) => module.RoutingPanel));
const RoutingStatus = later(() => import("./RoutingStatus").then((module) => module.RoutingStatus));

export default defineFeature({
  id: "routing",
  title: "Routing by results",
  capabilities: [
    {
      id: "electoral_routing", title: "Route each message by results", pane: "council", needs: "", widens_ai: false,
      note: "Sends a message that would go to several AIs to the one or two that did best at that kind of work, by your evaluation runs and ratings. Naming an AI with @ always wins.",
    },
  ],
  tiles: [
    {
      id: "routing", station: "direct", order: 45, title: "Route each message by results", keywords: "election vote decide complexity trace who answers",
      capability: "electoral_routing", panel: "routing",
      note: "Sends a message that would go to several AIs to the one or two that did best at that kind of work, by your evaluation runs and ratings. Naming an AI with @ always wins.",
    },
  ],
  panels: { "routing": RoutingPanel },
  slots: { "topbar-status": [{ id: "routing-status", label: "Routing", title: "", render: RoutingStatus }] },
  demoOpen: { param: "routing", panel: "routing" },
});
