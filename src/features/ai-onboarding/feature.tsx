// Getting to know an AI that joined the council. The engine notices it, asks it and keeps what was
// seen (src-tauri/src/ai_onboarding.rs); the tile says when somebody waits.
import { later } from "../../later";
import { capabilityOn } from "../capabilities";
import { onSignal } from "../backend";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { onboardingRows } from "./api";
import "../fields.css";

const OnboardingPanel = later(() => import("./OnboardingPanel").then((module) => module.OnboardingPanel));

async function report() {
  if (!capabilityOn("ai_onboarding")) { reportTile("ai-onboarding", null); return; }
  try {
    const rows = await onboardingRows(), waiting = rows.filter((row) => row.waiting), asking = rows.filter((row) => row.asking);
    reportTile("ai-onboarding", asking.length ? { kind: "working", text: `Asking ${asking[0].name}` } : waiting.length ? { kind: "needs", text: waiting.length === 1 ? `${waiting[0].name} is new` : `${waiting.length} are new` } : null);
  } catch (error) { console.error("The onboarding state could not be read.", error); }
}

export default defineFeature({
  id: "ai-onboarding",
  title: "Get to know a new AI",
  capabilities: [{
    id: "ai_onboarding",
    title: "Get to know a new AI",
    note: "Notices an AI that joins the council. When you start it, asks that AI a few short questions that can be checked, and then gives it a briefing that fits what it can hold.",
    pane: "council",
    needs: "",
    widens_ai: false,
  }],
  tiles: [{
    id: "ai-onboarding", station: "direct", order: 63, title: "Get to know a new AI", keywords: "onboarding handshake check briefing member join preferred skills tools",
    note: "Check a new member, choose its preferred skills and tools, and brief it within what it can hold.",
    capability: "ai_onboarding", panel: "ai-onboarding",
  }],
  panels: { "ai-onboarding": OnboardingPanel },
  demoOpen: { param: "onboarding", panel: "ai-onboarding" },
  start: () => {
    void report();
    const stops = [onSignal("ai_onboarding/changed", () => void report()), onSignal("features", () => void report())];
    return () => stops.forEach((stop) => stop());
  },
});
