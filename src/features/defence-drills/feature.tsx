// Practised attacks on Consilium's own guards, with made-up data. The engine's half is
// defence_drills.rs.
import { later } from "../../later";
import { onSignal } from "../backend";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { drillView } from "./api";
import { tileState } from "./drills.mjs";
import "../change-review/change-review.css";

const DrillsPanel = later(() => import("./DrillsPanel").then((module) => module.DrillsPanel));

export default defineFeature({
  id: "defence-drills",
  title: "Defence drills",
  capabilities: [{
    id: "defence_drills", title: "Defence drills", pane: "application", needs: "", widens_ai: false,
    note: "Practises attacks on Consilium's own guards once a week and after an update, with made-up data on this computer. It says so in the chat only when one gets through.",
  }],
  tiles: [{
    id: "defence-drills", station: "guard", order: 220, title: "Defence drills", keywords: "security simulation threat attack red team test guards",
    capability: "defence_drills", panel: "defence-drills",
    note: "Practises attacks on Consilium's own guards with made-up data, and shows which ones hold.",
  }],
  panels: { "defence-drills": DrillsPanel },
  demoOpen: { param: "drills", panel: "defence-drills" },
  start: () => {
    const look = () => void drillView().then((view) => reportTile("defence-drills", tileState(view.runs))).catch(() => reportTile("defence-drills", null));
    look();
    return onSignal("defence_drills/changed", look);
  },
});
