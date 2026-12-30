import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";

const ProfilePanel = later(() => import("./ProfilePanel").then((module) => module.ProfilePanel));

export default defineFeature({
  id: "self-profile",
  title: "Measured record of each AI",
  capabilities: [
    {
      id: "self_profile", title: "Measured record of each AI", pane: "council", needs: "", widens_ai: true,
      note: "Counts what each AI did here in the last 30 days, such as failed and repeated commands, and tells each AI its own figures so that it can do better.",
    },
  ],
  tiles: [
    {
      id: "self-profile", station: "measure", order: 30, title: "Measured record of each AI", keywords: "profile errors repeated commands cache speed",
      capability: "self_profile", panel: "self-profile",
      note: "Counts what each AI did here in the last 30 days, such as failed and repeated commands, and tells each AI its own figures so that it can do better.",
    },
  ],
  panels: { "self-profile": ProfilePanel },
  demoOpen: { param: "profile", panel: "self-profile" },
});
