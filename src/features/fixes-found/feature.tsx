// Bugs/Fixes found: what the AIs put right on the way to something else, followed until it is on
// main. The work is the engine's (fixes_found.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "../evolve/evolve.css";

const FixesFoundPanel = later(() => import("./FixesFoundPanel").then((module) => module.FixesFoundPanel));

export default defineFeature({
  id: "fixes-found",
  title: "Bugs/Fixes found",
  capabilities: [{
    id: "fixes_found",
    title: "Keep a Bugs/Fixes found list",
    note: "When an AI finds or fixes a fault on the way to something else, it goes on one list with its commit, and a note in the chat says so. Consilium keeps the commit safe and follows it until it is on main.",
    pane: "council",
    needs: "",
    widens_ai: false,
  }, {
    id: "fixes_push",
    title: "Push checked fixes to main",
    note: "Takes each fix on the Bugs/Fixes found list to your project's main branch at its origin, without asking each time. Only that one commit goes, after the project's checks passed with it on the newest main. The checks run what the AI wrote, with your rights. Never by force.",
    pane: "council",
    needs: "Keep a Bugs/Fixes found list, and a project with an origin you may push to",
    widens_ai: true,
  }],
  tiles: [{
    id: "fixes-found", station: "build", order: 63, title: "Bugs/Fixes found", keywords: "bug fix found list lost commit push main notification",
    capability: "fixes_found", panel: "fixes-found",
    note: "Every fault the AIs found or fixed on the way to something else, and whether its fix is on main yet.",
  }, {
    id: "fixes-push", station: "build", order: 63, title: "Fixes to main", keywords: "push main checked fix automatic origin",
    capability: "fixes_push", panel: "fixes-found",
    note: "Checks each fix on the list alone on the newest main, and pushes what passes.",
  }],
  panels: { "fixes-found": FixesFoundPanel },
  demoOpen: { param: "fixes", panel: "fixes-found" },
});
