// The isolation ladder: which wall commands run behind on this computer, and what they changed in
// a throwaway copy (src-tauri/src/isolation).
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./isolation.css";

const IsolationPanel = later(() => import("./IsolationPanel").then((module) => module.IsolationPanel));

export default defineFeature({
  id: "isolation",
  title: "Isolation",
  capabilities: [{
    id: "isolation_ladder", title: "Run command boxes behind a wall", pane: "access", needs: "", widens_ai: false,
    note: "Each command box runs in the strongest isolation that works on this computer: a small virtual machine, a container, the system's sandbox, or a throwaway copy of the project. The result says which one it was. A box that installs software or needs administrator rights runs outside, after you approve it.",
  }, {
    id: "isolate_ai_turns", title: "Keep the AIs' own programs in the project folder", pane: "access", needs: "bubblewrap on Linux; macOS has its own; Windows has none", widens_ai: false,
    note: "An AI that may change files works behind the system's sandbox. Its program, and every command it runs, can then write only in its project folder, its own settings, the tools' caches and the temporary folder. It can still read your files and use the network.",
  }],
  tiles: [{
    id: "isolation", station: "guard", order: 20, title: "Isolation", keywords: "sandbox container docker podman vm virtual machine bubblewrap worktree jail wall",
    capability: "isolation_ladder", panel: "isolation",
    note: "Runs command boxes in the strongest isolation that works on this computer, and says which one it was.",
  }, {
    id: "isolate-turns", station: "guard", order: 21, title: "AI programs in the project folder", keywords: "sandbox write protection bubblewrap turn wall",
    capability: "isolate_ai_turns", panel: "isolation",
    note: "An AI that may change files can then write only in its project, its own settings and temporary folders.",
  }],
  panels: { "isolation": IsolationPanel },
  demoOpen: { param: "isolation", panel: "isolation" },
});
