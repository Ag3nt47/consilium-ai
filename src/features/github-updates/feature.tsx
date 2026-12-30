import { useSyncExternalStore } from "react";
import { later } from "../../later";
import { defineFeature, type FeatureContext } from "../registry";
import { readSettingsPane, subscribeSettingsPane } from "../settings-pane";
import "./github-updates.css";

const GitHubUpdates = later(() => import("./GitHubUpdates").then((module) => module.GitHubUpdates));

function Settings({ ctx }: { ctx: FeatureContext }) {
  const selected = useSyncExternalStore(subscribeSettingsPane, readSettingsPane);
  // All panes mount at once. Keep this one searchable without scanning installed
  // items or retaining a review when the person leaves.
  if (selected !== "settings-github-updates") return <h4>Check installed tools, skills, modules and projects</h4>;
  if (!ctx.inApp) return <p className="muted small">Open the desktop app to check installed tools, skills, modules and projects.</p>;
  return <GitHubUpdates />;
}

export default defineFeature({
  id: "github-updates",
  title: "GitHub updates",
  settingsPane: { id: "github-updates", title: "GitHub updates", render: Settings },
  tiles: [{
    id: "github-updates", station: "app", order: 15, title: "GitHub updates",
    keywords: "tools skills modules projects repository release installer",
    note: "Link installed items to GitHub, check for new versions and review changes.",
    open: (ctx) => ctx.openSettings("github-updates"), openLabel: "Settings",
  }],
});
