// Upkeep that needs no message: when the night shift begins by itself, where its jobs stand, which
// copy has which file, and faults handed back. The work is the engine's (idle_maintenance.rs,
// night_checkpoint.rs, file_claims.rs, repair_feedback.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./self-maintenance.css";

const SelfMaintenancePanel = later(() => import("./SelfMaintenancePanel").then((module) => module.SelfMaintenancePanel));

export default defineFeature({
  id: "self-maintenance",
  title: "Upkeep by itself",
  capabilities: [{
    id: "idle_maintenance",
    title: "Start the night shift when the council is idle",
    note: "When nobody has written for twenty minutes and nothing runs, the night shift takes its next job at any hour, with the project, limits and yes to commands you set there. When you write or an update is ready, it finishes that job and begins no other.",
    pane: "council",
    needs: "",
    widens_ai: true,
  }, {
    id: "file_claims",
    title: "Keep work in copies out of each other's files",
    note: "When several conversations or night-shift jobs change one project in copies of their own, each file belongs to the first that changed it. The AIs in the others are told its name and whose it is, and a job that holds a file of another is not accepted.",
    pane: "council",
    needs: "",
    widens_ai: true,
  }, {
    id: "repair_feedback",
    title: "Hand faults straight back to the AI that made them",
    note: "Check changed files for broken syntax, merge markers and missing imports. Ask for repairs at most twice, using your allowance. When several AIs answer, only verified edits go back to their authors. You see the other faults.",
    pane: "council",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "idle-maintenance", station: "build", order: 64, title: "Upkeep when idle", keywords: "self maintenance night shift idle checkpoint resume",
    capability: "idle_maintenance", panel: "self-maintenance",
    note: "Lets the night shift begin by itself when nobody needs the council, and shows where each of its jobs stands.",
  }, {
    id: "file-claims", station: "guard", order: 64, title: "Who has which file", keywords: "ownership worktree copies conflict parallel",
    capability: "file_claims", panel: "self-maintenance",
    note: "Keeps work in separate copies of a project out of each other's files.",
  }, {
    id: "repair-feedback", station: "build", order: 66, title: "Faults handed back", keywords: "repair syntax validation feedback broken",
    capability: "repair_feedback", panel: "self-maintenance",
    note: "Reads the files an AI just changed and hands broken ones straight back to it.",
  }],
  panels: { "self-maintenance": SelfMaintenancePanel },
  demoOpen: { param: "upkeep", panel: "self-maintenance" },
});
