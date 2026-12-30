// A change tried on a copy of the project before it touches the real one (rehearsal.rs).
import "./rehearsal.css";
import { later } from "../../later";
import { defineFeature } from "../registry";

const Panel = later(() => import("./Panel").then((module) => module.Panel));

export default defineFeature({
  id: "rehearsal",
  title: "Rehearse a change",
  capabilities: [{
    id: "rehearsal", title: "Rehearse a change on a copy",
    note: "Tries a command or a patch on a copy of the project, with a check before and after, and shows every file that came out different. You allow each command once. A copy is not a sandbox: the command still runs as you.",
    pane: "tools", needs: "Git, and a project in the conversation", widens_ai: false,
  }],
  tiles: [{
    id: "rehearsal", station: "guard", order: 60, title: "Rehearse a change", keywords: "digital twin copy dry run try diff before after safe", capability: "rehearsal", panel: "rehearsal",
    note: "Tries a command or a patch on a copy of the project and shows what it would change and whether your check still passes.",
  }],
  panels: { "rehearsal": Panel },
  demoOpen: { param: "rehearsal", panel: "rehearsal" },
});
