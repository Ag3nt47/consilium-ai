// Who is writing and how fast, how long answers take, connectors that had to start again, and the
// round trip to each linked computer. Measured from what the window hears anyway.
import { later } from "../../later";
import { defineFeature } from "../registry";
import { listen, measured } from "./store";
import "./live-monitor.css";

const MonitorDrawer = later(() => import("./MonitorDrawer").then((module) => module.MonitorDrawer));

export default defineFeature({
  id: "live-monitor",
  title: "Live monitor",
  tiles: [{
    id: "live-monitor", station: "measure", order: 45, title: "Live monitor", keywords: "latency speed rate restarts devices computers round trip telemetry automation autonomy auto-run auto-continue",
    panel: "live-monitor",
    note: "How fast each AI is writing, how long answers take, connectors that had to start again, and the round trip to your other computers. Review or turn off automation.",
    state: () => {
      const count = Object.keys(measured().working).length;
      return count ? { kind: "working", text: `${count} at work` } : { kind: "ready" };
    },
  }],
  panels: { "live-monitor": MonitorDrawer },
  start: listen,
  demoOpen: { param: "monitor", panel: "live-monitor" },
});
