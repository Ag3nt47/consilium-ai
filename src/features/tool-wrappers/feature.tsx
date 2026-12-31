import { later } from "../../later";
import { defineFeature } from "../registry";
import "../fields.css";

const ToolWrappersPanel = later(() => import("./ToolWrappersPanel").then((module) => module.ToolWrappersPanel));

export default defineFeature({
  id: "tool-wrappers",
  title: "Tool wrappers",
  capabilities: [{
    id: "tool_wrappers",
    title: "Tool wrappers",
    note: "Makes a small script around a command line tool that passes on only the options you choose. Reading a program's help runs it once with --help and once with --version, and asks you first.",
    pane: "tools",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "tool-wrappers", station: "build", order: 60, title: "Tool wrappers", keywords: "command line cli script wrapper options",
    note: "A small script around a command line tool that passes on only the options you choose.",
    capability: "tool_wrappers", panel: "tool-wrappers",
  }],
  panels: { "tool-wrappers": ToolWrappersPanel },
  demoOpen: { param: "toolwrappers", panel: "tool-wrappers" },
});
