import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";
import { start } from "./start";

const EvaluationPanel = later(() => import("./EvaluationPanel").then((module) => module.EvaluationPanel));
const BenchmarkPanel = later(() => import("./BenchmarkPanel").then((module) => module.BenchmarkPanel));
const EdgeCasesPanel = later(() => import("./EdgeCasesPanel").then((module) => module.EdgeCasesPanel));

export default defineFeature({
  id: "evaluation",
  title: "Evaluation and benchmarks",
  capabilities: [
    {
      id: "evaluation_suite", title: "Evaluation suite", pane: "council", needs: "", widens_ai: false,
      note: "Gives the AIs you pick the same made-up tasks and shows which of them were right, how long they took and how many tokens they used. You start every run and see the number of requests first.",
    },
    {
      id: "efficiency_benchmark", title: "Efficiency benchmark", pane: "council", needs: "", widens_ai: false,
      note: "Measures once a day how much Consilium would send for the same made-up conversations and whether its guards still hold. It asks no AI and costs nothing.",
    },
  ],
  tiles: [
    {
      id: "evaluation", station: "measure", order: 10, title: "Evaluation suite", keywords: "benchmark test quality accuracy tokens latency compare",
      capability: "evaluation_suite", panel: "evaluation",
      note: "Gives the AIs you pick the same made-up tasks and shows which of them were right, how long they took and how many tokens they used. You start every run and see the number of requests first.",
    },
    {
      id: "efficiency-benchmark", station: "measure", order: 20, title: "Efficiency benchmark", keywords: "tokens prompt size regression guards secrets daily",
      capability: "efficiency_benchmark", panel: "efficiency-benchmark",
      note: "Measures once a day how much Consilium would send for the same made-up conversations and whether its guards still hold. It asks no AI and costs nothing.",
    },
    {
      id: "edge-cases", station: "build", order: 120, title: "Edge cases for a program", keywords: "synthetic test data json csv fuzz boundary",
      panel: "edge-cases",
      note: "Turns a few of your records into made-up ones that programs trip over: nothing, too much, the 29th of February, text that looks like a formula. None of your values is used.",
    },
  ],
  panels: { "evaluation": EvaluationPanel, "efficiency-benchmark": BenchmarkPanel, "edge-cases": EdgeCasesPanel },
  start,
  demoOpen: { param: "evaluation", panel: "evaluation" },
});
