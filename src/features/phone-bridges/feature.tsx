// Telegram, Discord and Matrix next to Signal: one paired chat each (messenger/ in the engine).
import { later } from "../../later";
import { onSignal } from "../backend";
import { capabilityOn } from "../capabilities";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { bridgesView } from "./api";

const BridgesPanel = later(() => import("./BridgesPanel").then((module) => module.BridgesPanel));

async function report() {
  if (!capabilityOn("phone_bridges")) return reportTile("phone-bridges", null);
  const bridges = (await bridgesView().catch(() => null))?.bridges;
  if (!bridges) return;
  const count = (state: string) => bridges.filter((bridge) => bridge.state === state).length;
  reportTile("phone-bridges", count("failed") ? { kind: "failed", text: `${count("failed")} stopped` }
    : count("pairing") ? { kind: "needs", text: "Waits for your code" }
    : count("connecting") ? { kind: "working", text: "Connecting" }
    : count("on") ? { kind: "on", text: `${count("on")} connected` } : { kind: "needs", text: "Set up" });
}

export default defineFeature({
  id: "phone-bridges",
  title: "Phone bridges",
  capabilities: [{
    id: "phone_bridges", title: "Telegram, Discord and Matrix", pane: "connections", needs: "the secrets vault, for the bot's token", widens_ai: false,
    note: "Write to your AIs from your phone through a bot of your own. Only the one chat you pair is heard, and the service can read what passes through it.",
  }],
  tiles: [{
    id: "phone-bridges", station: "reach", order: 60, title: "Phone bridges", keywords: "telegram discord matrix element bot phone chat message mobile",
    capability: "phone_bridges", panel: "phone-bridges",
    note: "Telegram, Discord or Matrix: write to your AIs from your phone, and answer what they ask.",
  }],
  panels: { "phone-bridges": BridgesPanel },
  demoOpen: { param: "bridges", panel: "phone-bridges" },
  start() {
    void report();
    const stops = [onSignal("phone-bridges/*", () => void report()), onSignal("features", () => void report())];
    return () => stops.forEach((stop) => stop());
  },
});
