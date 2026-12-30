// How long the window's requests to the engine wait and run (step_times.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";

const StepTimesPanel = later(() => import("./StepTimesPanel").then((module) => module.StepTimesPanel));

export default defineFeature({
  id: "step-times",
  title: "The app's own steps",
  capabilities: [{
    id: "step_times",
    title: "Measure how long the app's own steps take",
    note: "Counts and milliseconds for each kind of request the window makes, kept on this computer. Never what was asked or answered. The night shift can use the slowest ones as evidence.",
    pane: "application",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "step-times", station: "measure", order: 64, title: "The app's own steps", keywords: "profiling performance slow latency requests",
    capability: "step_times", panel: "step-times",
    note: "How long each kind of request to the engine waits and runs.",
  }],
  panels: { "step-times": StepTimesPanel },
  demoOpen: { param: "steptimes", panel: "step-times" },
});
