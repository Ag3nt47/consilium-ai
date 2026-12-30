// A signed folder that shows, without a network, what was checked in a project. The engine's half
// is evidence_pack.rs.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "../change-review/change-review.css";

const EvidencePanel = later(() => import("./EvidencePanel").then((module) => module.EvidencePanel));

export default defineFeature({
  id: "evidence-pack",
  title: "Evidence packs",
  capabilities: [{
    id: "evidence_pack", title: "Evidence packs", pane: "tools", needs: "a project folder that is a Git project", widens_ai: false,
    note: "Lets you make a signed folder that shows what was checked in a project and what was found. It can be read and checked on a computer without a network. Nothing is sent.",
  }],
  tiles: [{
    id: "evidence-pack", station: "guard", order: 230, title: "Evidence packs", keywords: "compliance audit sbom air gapped offline signature report cyclonedx",
    capability: "evidence_pack", panel: "evidence-pack",
    note: "A signed folder that shows what was checked in a project and what was found. It can be checked on a computer without a network.",
  }],
  panels: { "evidence-pack": EvidencePanel },
  demoOpen: { param: "evidence", panel: "evidence-pack" },
});
