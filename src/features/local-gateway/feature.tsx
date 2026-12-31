// The door for other apps: fixed actions behind a key, on this computer only (gateway/ in the engine).
import { later } from "../../later";
import { onSignal } from "../backend";
import { capabilityOn } from "../capabilities";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { gatewayView } from "./api";

const GatewayPanel = later(() => import("./GatewayPanel").then((module) => module.GatewayPanel));

async function report() {
  if (!capabilityOn("local_gateway")) return reportTile("local-gateway", null);
  const view = await gatewayView().catch(() => null);
  if (!view) return;
  reportTile("local-gateway", view.problem ? { kind: "failed", text: "Not listening" } : view.suggestions.length ? { kind: "needs", text: `${view.suggestions.length} suggested` }
    : view.open ? { kind: "working", text: "Tunnel open" } : view.listening ? { kind: "on", text: `${view.apps.length} let in` } : { kind: "ready", text: "No app yet" });
}

export default defineFeature({
  id: "local-gateway",
  title: "Gateway for other apps",
  capabilities: [{
    id: "local_gateway", title: "Let other apps reach Consilium", pane: "connections", needs: "", widens_ai: true,
    note: "A custom GPT, a connector on claude.ai or a script can use a few fixed actions with a key you make. It listens on this computer only, and runs no commands.",
  }],
  tiles: [{
    id: "local-gateway", station: "reach", order: 61, title: "Gateway for other apps", keywords: "custom gpt actions connector mcp server api tunnel cloudflare tailscale funnel openapi rpc remote",
    capability: "local_gateway", panel: "local-gateway",
    note: "Let a custom GPT, claude.ai or a script use a few fixed actions here, with a key you make.",
  }],
  panels: { "local-gateway": GatewayPanel },
  demoOpen: { param: "gateway", panel: "local-gateway" },
  start() {
    void report();
    const stops = [onSignal("local-gateway/*", () => void report()), onSignal("features", () => void report())];
    return () => stops.forEach((stop) => stop());
  },
});
