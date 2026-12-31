// A picture of the screen, cut and covered by the person before it is added to a message.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./screen-shot.css";

const ScreenShotPanel = later(() => import("./ScreenShotPanel").then((module) => module.ScreenShotPanel));

export default defineFeature({
  id: "screen-shot",
  title: "Picture of the screen",
  tiles: [{
    id: "screen-shot", station: "direct", order: 45, title: "Picture of the screen", keywords: "screenshot capture grab crop redact image display",
    panel: "screen-shot", openLabel: "Take one",
    note: "Takes a picture when you press the button. You cut it and cover what is private before you add it to a message.",
  }],
  slots: {
    "composer-actions": [{ id: "screen-shot", label: "Screenshot", title: "Take a picture of the screen for this message", when: (ctx) => !!ctx.conversation, run: (ctx) => ctx.open("screen-shot") }],
  },
  panels: { "screen-shot": ScreenShotPanel },
  demoOpen: { param: "screenshot", panel: "screen-shot" },
});
