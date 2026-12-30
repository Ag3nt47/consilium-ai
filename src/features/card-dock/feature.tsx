// Cards from any conversation, kept together at the side with their newest version.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./card-dock.css";

const DockDrawer = later(() => import("./DockDrawer").then((module) => module.DockDrawer));

export default defineFeature({
  id: "card-dock",
  title: "Card dock",
  tiles: [{
    id: "card-dock", station: "direct", order: 55, title: "Card dock", keywords: "widget pin keep board side panel",
    panel: "card-dock", leaves: true,
    note: "Keeps cards from any conversation beside the chat, each in its newest version. You can answer them there. Press Dock on a card to add it.",
  }],
  slots: {
    "topbar-tools": [{ id: "card-dock", label: "Dock", title: "Cards you kept, from any conversation", pressed: (ctx) => ctx.isOpen("card-dock"), run: (ctx) => (ctx.isOpen("card-dock") ? ctx.close("card-dock") : ctx.open("card-dock")) }],
  },
  drawers: { "card-dock": DockDrawer },
  demoOpen: { param: "dock", panel: "card-dock" },
});
