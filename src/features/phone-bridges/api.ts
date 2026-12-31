import { command } from "../backend";

export type Service = "telegram" | "discord" | "matrix";
export type Follow = "asked" | "requests" | "all";
export interface Bridge {
  service: Service;
  state: "off" | "pairing" | "connecting" | "on" | "failed";
  detail: string;
  bot: string;
  person: string;
  server: string;
  follow: Follow;
  code: string;
  until: number;
  received: number | null;
  sent: number | null;
}
export interface BridgesView { blocked: string; bridges: Bridge[] }
export type BridgeStep =
  | { what: "connect"; service: Service; server: string; token: string; person: string }
  | { what: "disconnect" | "test"; service: Service }
  | { what: "follow"; service: Service; follow: Follow };

const off = (service: Service): Bridge => ({ service, state: "off", detail: "", bot: "", person: "", server: "", follow: "asked", code: "", until: 0, received: null, sent: null });
let demo: Bridge[] = [
  { ...off("telegram"), state: "on", bot: "@my_council_bot", person: "@ada", server: "api.telegram.org", received: Date.now() - 240_000, sent: Date.now() - 180_000 },
  off("discord"),
  { ...off("matrix"), state: "failed", bot: "@council:example.org", person: "@ada:example.org", server: "matrix.example.org",
    detail: "The Matrix room does not hold you and the bot alone, so nothing is sent there. Remove the others, or connect again with a new room." },
];

// The browser demo pairs with nobody: it only shows what the steps look like.
function demoStep(step: BridgeStep) {
  demo = demo.map((bridge) => {
    if (bridge.service !== step.service) return bridge;
    if (step.what === "connect") return { ...off(step.service), state: "pairing", bot: "@demo_bot", person: step.person, server: step.server || "example.org", code: "DEMQCDE7", until: Date.now() + 600_000 };
    if (step.what === "disconnect") return off(step.service);
    if (step.what === "follow") return { ...bridge, follow: step.follow };
    return { ...bridge, sent: Date.now() };
  });
  return { blocked: "", bridges: demo };
}

export const bridgesView = command<object, BridgesView>("messenger_view", () => ({ blocked: "", bridges: demo }));
export const bridgeStep = command<{ step: BridgeStep }, BridgesView>("messenger_step", ({ step }) => demoStep(step));
