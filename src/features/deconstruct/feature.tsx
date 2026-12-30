// Deconstruct and reassemble: a map of a project's parts, and the way back from it. The work is the
// engine's (src-tauri/src/deconstruct); here are its tile, its panel and what the demo shows.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./deconstruct.css";

const DeconstructPanel = later(() => import("./DeconstructPanel").then((module) => module.DeconstructPanel));

export default defineFeature({
  id: "deconstruct",
  title: "Deconstruct",
  capabilities: [{
    id: "deconstruct",
    title: "Deconstruct and reassemble",
    note: "Adds /deconstruct and /reassemble: a map of a project's parts, links and packages, and a copy of chosen parts once you approve it. The AIs of that chat are told the map, also those that cannot open the files themselves.",
    pane: "tools",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "deconstruct", station: "know", order: 60, title: "Deconstruct", keywords: "reassemble architecture dependencies map parts packages repository command",
    note: "Takes a project, a repository or a command apart into its parts and what they lean on, and puts chosen parts together again.",
    capability: "deconstruct", panel: "deconstruct",
  }],
  panels: { "deconstruct": DeconstructPanel },
  demoOpen: { param: "deconstruct", panel: "deconstruct" },
});
