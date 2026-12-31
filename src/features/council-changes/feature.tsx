// What the council changed, side by side: the folder, each AI's branch, a mission, one command.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./council-changes.css";

const ChangesPanel = later(() => import("./ChangesPanel").then((module) => module.ChangesPanel));

export default defineFeature({
  id: "council-changes",
  title: "Changes side by side",
  capabilities: [{
    id: "command_changes", title: "Keep what each command changed", pane: "council", needs: "A project folder that is a Git project", widens_ai: false,
    note: "Looks at the project before and after each command box and keeps the difference with the conversation, so you can read it side by side later. In a large project each command starts a little later.",
  }],
  tiles: [{
    id: "council-changes", station: "build", order: 25, title: "Changes side by side", keywords: "diff compare before after review branch commit mission command patch",
    panel: "council-changes", openLabel: "Read",
    note: "The old and the new text beside each other, for what is not committed, each AI’s branch, a mission or a single command. Reading changes nothing.",
    state: ({ conversation, workspace }) => ({ kind: "ready", text: !conversation ? "Open a conversation" : workspace ? "Ready" : "No project chosen" }),
  }, {
    id: "command-changes", station: "build", order: 26, title: "Keep what each command changed", keywords: "diff command box history before after",
    capability: "command_changes", panel: "council-changes",
    note: "Keeps the difference each command box made in the project, to read side by side later.",
  }],
  panels: { "council-changes": ChangesPanel },
  demoOpen: { param: "changes", panel: "council-changes" },
});
