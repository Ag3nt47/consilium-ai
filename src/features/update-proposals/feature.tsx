// One proposed update, from the evidence to the build that runs. The work is the engine's
// (update_proposal.rs); here are what could be proposed for, each proposal, and how far it is.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "../evolve/evolve.css";

const ProposalsPanel = later(() => import("./ProposalsPanel").then((module) => module.ProposalsPanel));

export default defineFeature({
  id: "update-proposals",
  title: "Propose one update from the evidence",
  capabilities: [{
    id: "update_proposals",
    title: "Propose one update from the evidence",
    note: "One AI writes a single small change for a failing check or an open entry of your project's list. It is tried in a copy, reviewed by another AI, and comes back as a branch. Every run and every merge asks you first.",
    pane: "tools",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "update-proposals", station: "build", order: 62, title: "Proposed updates", keywords: "candidate update repair failing check review release",
    capability: "update_proposals", panel: "update-proposals",
    note: "Turns one failing check or open entry into a small change, tried and reviewed apart, and shows when it is merged, released and running.",
  }],
  panels: { "update-proposals": ProposalsPanel },
  demoOpen: { param: "proposals", panel: "update-proposals" },
});
