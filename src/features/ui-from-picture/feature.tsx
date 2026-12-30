// A screen rebuilt as a web page from its picture, and the two laid over each other. The page is
// written by an AI in the chat; this asks for it and shows how close it came.
import "./ui-from-picture.css";
import { later } from "../../later";
import { defineFeature } from "../registry";

const Panel = later(() => import("./Panel").then((module) => module.Panel));

export default defineFeature({
  id: "ui-from-picture",
  title: "Screen from a picture",
  capabilities: [{
    id: "ui_from_picture", title: "Build a screen from a picture",
    note: "Sends a picture of a screen to the AI you choose, with a request to rebuild it as a web page, and lays the page over the picture so you can mark what differs. The picture goes to that AI when you press Send.",
    pane: "tools", needs: "An AI that can look at pictures", widens_ai: false,
  }],
  tiles: [{
    id: "ui-from-picture", station: "build", order: 61, title: "Build a screen from a picture", keywords: "ui to code screenshot mockup html css design image", capability: "ui_from_picture", panel: "ui-from-picture",
    note: "Turns a screenshot or mock-up into a web page and lays the two over each other to show what still differs.",
  }],
  panels: { "ui-from-picture": Panel },
  demoOpen: { param: "uipicture", panel: "ui-from-picture" },
});
