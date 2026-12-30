// Freeze controls: interrupt, kill or restart one AI, or all of them (src-tauri/src/freeze.rs).
// They need no switch: they end things, and a restart is the person's own click.
import { later } from "../../later";
import { defineFeature } from "../registry";

const FreezePanel = later(() => import("./FreezePanel").then((module) => module.FreezePanel));

export default defineFeature({
  id: "freeze",
  title: "Freeze controls",
  tiles: [{
    id: "freeze", station: "guard", order: 40, title: "Freeze controls", keywords: "interrupt kill restart stop force end process hang stuck",
    panel: "freeze",
    state: (ctx) => (ctx.speaking.length ? { kind: "working", text: `${ctx.speaking.length} at work` } : { kind: "ready", text: "Ready" }),
    note: "Interrupt, kill or restart one AI or all of them. Kill also ends every program the AI started.",
  }],
  panels: { "freeze": FreezePanel },
  demoOpen: { param: "freeze", panel: "freeze" },
});
