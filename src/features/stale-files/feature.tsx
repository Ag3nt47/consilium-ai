// What finished work left behind, with the proof that nothing is lost with it (stale_files.rs).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./stale-files.css";

const StaleFilesPanel = later(() => import("./StaleFilesPanel").then((module) => module.StaleFilesPanel));

export default defineFeature({
  id: "stale-files",
  title: "Clear up",
  capabilities: [{
    id: "stale_files",
    title: "Clear up after finished work",
    note: "Finds copies and merged branches that Consilium's own jobs left behind, and proves that nothing in them is missing from your project. You approve each piece before it is deleted.",
    pane: "application",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "stale-files", station: "guard", order: 74, title: "Clear up after finished work", keywords: "stale cleanup disk space copies branches worktrees delete",
    capability: "stale_files", panel: "stale-files",
    note: "Shows what finished jobs left on the disk, and deletes only what is proven to be nowhere needed.",
  }],
  panels: { "stale-files": StaleFilesPanel },
  demoOpen: { param: "clearup", panel: "stale-files" },
});
