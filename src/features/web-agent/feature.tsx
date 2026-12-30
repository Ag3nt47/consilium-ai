// A browser the AIs can work in, one approved plan at a time, and the person's own web tests.
import { later } from "../../later";
import { defineFeature } from "../registry";
import "./web-agent.css";

const WebAgentPanel = later(() => import("./WebAgentPanel").then((module) => module.WebAgentPanel));

export default defineFeature({
  id: "web-agent",
  title: "Browser and web tests",
  capabilities: [{
    id: "web_agent", title: "A browser for the AIs, one approved plan at a time", pane: "tools", needs: "Chrome, Edge, Brave or Chromium on this computer", widens_ai: true,
    note: "An AI can write a plan for a web page: open, click, type, check, take a picture. You see every step and every place it may reach, and nothing happens until you approve it. It runs in a separate, empty browser without your sign-ins. What the page shows goes to the AIs of the conversation. Your own web tests use the same browser.",
  }, {
    id: "web_pane_agent", title: "AIs in your open web page, one approved plan at a time", pane: "tools", needs: "Windows, and a web page open in the workspace", widens_ai: true,
    note: "An AI can write a plan for a web page you have open in the workspace: read it, click, type, take a picture. It acts with your sign-ins there. You approve each plan on a card and again in a system dialog, and the steps stop when the page leaves the places you approved or goes out of view. Passwords and files stay yours to give. What the page shows goes to the AIs of the conversation.",
  }],
  tiles: [{
    id: "web-agent", station: "build", order: 35, title: "Browser and web tests", keywords: "web page click type screenshot e2e end to end test site localhost playwright",
    capability: "web_agent", panel: "web-agent", openLabel: "Tests",
    note: "The AIs can use and check a web page after you approve the exact steps. Keep a plan as a test and run it with one press.",
  }, {
    id: "web-pane-agent", station: "build", order: 36, title: "AIs in your open web page", keywords: "web pane page click type sign-in signed in workspace browser act",
    capability: "web_pane_agent",
    note: "The AIs can read and use a web page you have open, with your sign-ins, after you approve the exact steps twice.",
  }],
  panels: { "web-agent": WebAgentPanel },
  demoOpen: { param: "webtests", panel: "web-agent" },
});
