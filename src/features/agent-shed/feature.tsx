import { later } from "../../later";
import { defineFeature } from "../registry";
import "../fields.css";

const AgentShedPanel = later(() => import("./AgentShedPanel").then((module) => module.AgentShedPanel));

export default defineFeature({
  id: "agent-shed",
  title: "Agent Shed",
  capabilities: [{
    id: "agent_shed",
    title: "Agent Shed",
    note: "Keeps specialised agents the council can give work to. The AIs can propose agents, and every change to the shed waits for your approval.",
    pane: "council",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "agent-shed", station: "direct", order: 62, title: "Agent Shed", keywords: "specialists agents personas roles create retire purge",
    note: "Specialised agents the council can give work to. Every change waits for your approval.",
    capability: "agent_shed", panel: "agent-shed",
  }],
  panels: { "agent-shed": AgentShedPanel },
  demoOpen: { param: "agentshed", panel: "agent-shed" },
});
