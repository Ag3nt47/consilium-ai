// Test-first repair: a test that fails because of the fault comes before the repair, and the
// result is a branch. The engine's half is repair_loop.rs.
import { later } from "../../later";
import { onSignal } from "../backend";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { repairView } from "./api";
import { tileState } from "./repairs.mjs";
import "../change-review/change-review.css";

const RepairPanel = later(() => import("./RepairPanel").then((module) => module.RepairPanel));

export default defineFeature({
  id: "repair-loop",
  title: "Test-first repair",
  capabilities: [{
    id: "repair_loop", title: "Test-first repair", pane: "tools", needs: "a Git project, a command that tests it, and an AI that may edit files", widens_ai: true,
    note: "AIs repair a fault in a copy of your project: first a test that fails because of it, then the change that makes it pass. You approve the fault and the test command, and the result is a branch. A failed check in a chat offers one.",
  }],
  tiles: [{
    id: "repair-loop", station: "build", order: 210, title: "Test-first repair", keywords: "tdd test driven self healing fix bug loop",
    capability: "repair_loop", panel: "repair-loop",
    note: "AIs repair a fault in a copy of your project. A test that fails because of it comes first, and the result waits on a branch.",
  }],
  panels: { "repair-loop": RepairPanel },
  demoOpen: { param: "repairloop", panel: "repair-loop" },
  start: () => {
    const look = () => void repairView({ conversation: null }).then((view) => reportTile("repair-loop", tileState(view.repairs))).catch(() => reportTile("repair-loop", null));
    look();
    return onSignal("repair_loop/changed", look);
  },
});
