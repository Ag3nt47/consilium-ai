import { onSignal } from "../backend";
import { reportTile } from "../tile-reports";
import { SKILLS } from "../measuring/figures.mjs";
import { benchmark, type Progress } from "./api";

async function readBenchmark() {
  // Without the engine's answer the tile says no more than that the switch is on.
  const view = await benchmark({}).catch(() => null);
  reportTile("efficiency-benchmark", view?.worse.length ? { kind: "failed", text: view.worse.length === 1 ? "1 thing got worse" : `${view.worse.length} things got worse` } : null);
}

/** The tiles say how far a run is and whether the last benchmark was worse. */
export function start() {
  void readBenchmark();
  const stops = [
    onSignal<Progress | null>("evaluation/changed", (now) => reportTile("evaluation", now ? { kind: "working", text: `${now.done} of ${now.total}${now.skill ? `, ${SKILLS[now.skill] ?? now.skill}` : ""}` } : null)),
    onSignal("benchmark/changed", () => void readBenchmark()),
  ];
  return () => stops.forEach((stop) => stop());
}
