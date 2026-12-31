// Clients for other APIs, made from their OpenAPI description (api_clients/ in the engine).
import { later } from "../../later";
import { onSignal } from "../backend";
import { capabilityOn } from "../capabilities";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { apiClients } from "./api";

const ApiClientsPanel = later(() => import("./ApiClientsPanel").then((module) => module.ApiClientsPanel));

async function report() {
  if (!capabilityOn("api_clients")) return reportTile("api-clients", null);
  const clients = await apiClients().catch(() => null);
  if (clients) reportTile("api-clients", clients.length ? { kind: "on", text: `${clients.length} set up` } : { kind: "ready", text: "None yet" });
}

export default defineFeature({
  id: "api-clients",
  title: "API clients",
  capabilities: [
    {
      id: "api_clients", title: "Clients for other APIs", pane: "tools", needs: "", widens_ai: false,
      note: "Give an OpenAPI file and get typed TypeScript or Python code for it, and a place to try its calls. Nothing is sent until you press Send.",
    },
    {
      id: "api_calls", title: "Let an AI ask to call those APIs", pane: "tools", needs: "an API client of yours", widens_ai: true,
      note: "An AI may ask for one call at a time. You see the exact address and body, approve each one, and no AI sees the key.",
    },
  ],
  tiles: [{
    id: "api-clients", station: "build", order: 60, title: "API clients", keywords: "openapi swagger rest generate code typescript python sdk endpoint call rpc",
    capability: "api_clients", panel: "api-clients",
    note: "Typed code from an OpenAPI file, and calls that you or an AI can make with your yes.",
  }, {
    id: "api-calls", station: "build", order: 61, title: "API calls by an AI", keywords: "openapi request endpoint approve key",
    capability: "api_calls", panel: "api-clients",
    note: "An AI may ask for one call to an API of yours. You see it whole and approve each one.",
  }],
  panels: { "api-clients": ApiClientsPanel },
  demoOpen: { param: "apiclients", panel: "api-clients" },
  start() {
    void report();
    const stops = [onSignal("api-clients/*", () => void report()), onSignal("features", () => void report())];
    return () => stops.forEach((stop) => stop());
  },
});
