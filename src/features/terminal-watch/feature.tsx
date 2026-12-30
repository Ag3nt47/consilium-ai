// The live terminal: the commands the AIs and the command boxes run, and what they print, as it
// happens. The engine keeps it in memory only (src-tauri/src/live_runs.rs).
import { later } from "../../later";
import { capabilityOn } from "../capabilities";
import { defineFeature } from "../registry";
import "./terminal-watch.css";

const TerminalDrawer = later(() => import("./TerminalDrawer").then((module) => module.TerminalDrawer));

export default defineFeature({
  id: "terminal-watch",
  title: "Live terminal",
  capabilities: [{
    id: "terminal_watch", title: "Watch the terminal", pane: "tools", needs: "", widens_ai: false,
    note: "Shows the commands the AIs run and what they print, as it happens, in a drawer beside the chat. Kept in memory only, with secrets masked, and forgotten when you turn it off or close Consilium.",
  }],
  tiles: [{
    id: "terminal-watch", station: "guard", order: 50, title: "Live terminal", keywords: "watch output stdout stderr log shell console commands",
    capability: "terminal_watch", panel: "terminal-watch",
    note: "The commands the AIs run and what they print, as it happens, beside the chat. Each one can be stopped from there.",
  }],
  drawers: { "terminal-watch": TerminalDrawer },
  slots: {
    "topbar-tools": [{
      id: "terminal-watch", label: "Terminal", title: "Watch the commands the AIs run",
      when: () => capabilityOn("terminal_watch"), pressed: (ctx) => ctx.isOpen("terminal-watch"),
      run: (ctx) => (ctx.isOpen("terminal-watch") ? ctx.close("terminal-watch") : ctx.open("terminal-watch")),
    }],
  },
  demoOpen: { param: "terminal", panel: "terminal-watch" },
});
