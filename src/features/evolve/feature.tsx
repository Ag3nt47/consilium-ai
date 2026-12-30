// Better code by trial and measurement. The work is the engine's (evolve.rs); here are the form a
// run is asked with, the changes it tried, and the way to the winner.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./evolve.css";

const EvolvePanel = later(() => import("./EvolvePanel").then((module) => module.EvolvePanel));

export default defineFeature({
  id: "evolve",
  title: "Improve code by trial and measurement",
  capabilities: [{
    id: "evolve_code",
    title: "Improve code by trial and measurement",
    note: "The AIs write many small variations of files you choose. Each is checked and measured in a copy of the project, and only what measures better is offered to you, on a branch. Every run and every merge asks you first.",
    pane: "tools",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "evolve", station: "build", order: 60, title: "Trial and measurement", keywords: "evolve optimise optimize faster benchmark performance variations genetic",
    capability: "evolve_code", panel: "evolve",
    note: "Tries many small changes to files you choose, in a copy, and keeps only what measures better. You approve the run and the merge.",
  }],
  panels: { "evolve": EvolvePanel },
  demoOpen: { param: "evolve", panel: "evolve" },
});
