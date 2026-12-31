import { later } from "../../later";
import { defineFeature } from "../registry";
import "../measuring/measuring.css";

const LimitsPanel = later(() => import("./LimitsPanel").then((module) => module.LimitsPanel));

export default defineFeature({
  id: "spend-limits",
  title: "Spending limits",
  capabilities: [
    {
      id: "spend_limits", title: "Spending limits", pane: "council", needs: "", widens_ai: false,
      note: "Lets a cloud AI sit out once it has used what you allow in 24 hours, and shows what the next message is likely to use.",
    },
  ],
  tiles: [
    {
      id: "spend-limits", station: "measure", order: 25, title: "Spending limits", keywords: "budget cost price tokens projection forecast money",
      capability: "spend_limits", panel: "spend-limits",
      note: "Lets a cloud AI sit out once it has used what you allow in 24 hours, and shows what the next message is likely to use.",
    },
  ],
  panels: { "spend-limits": LimitsPanel },
  slots: { "usage-actions": [{ id: "spend-limits", label: "Spending limits", title: "What the cloud AIs may use in 24 hours", run: (ctx) => ctx.open("spend-limits") }] },
  demoOpen: { param: "limits", panel: "spend-limits" },
});
