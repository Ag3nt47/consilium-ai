import { later } from "../../later";
import { defineFeature } from "../registry";
import "../fields.css";

const SkillVaultPanel = later(() => import("./SkillVaultPanel").then((module) => module.SkillVaultPanel));

export default defineFeature({
  id: "skill-vault",
  title: "Skill vault",
  capabilities: [{
    id: "skill_vault",
    title: "Skill vault",
    note: "Keeps instructions you approved, with versions and checksums. The AIs are given the one that fits a request, and can propose new ones for you to approve.",
    pane: "tools",
    needs: "",
    widens_ai: true,
  }],
  tiles: [{
    id: "skill-vault", station: "know", order: 61, title: "Skill vault", keywords: "skills runbooks instructions handoff index versions",
    note: "Instructions you approved, with their versions and checksums. Hand chosen ones to an AI in this chat.",
    capability: "skill_vault", panel: "skill-vault",
  }],
  panels: { "skill-vault": SkillVaultPanel },
  demoOpen: { param: "skillvault", panel: "skill-vault" },
});
