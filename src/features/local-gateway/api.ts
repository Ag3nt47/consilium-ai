import { command } from "../backend";

export interface Suggestion { id: string; app: string; conversation: string; text: string; at: number }
export interface GatewayView {
  listening: number | null;
  problem: string;
  apps: { id: string; name: string; actions: string[]; conversations: string[]; made: number }[];
  /** Id, words, and whether it leaves something here. */
  actions: [string, string, boolean][];
  /** Id and title. */
  conversations: [string, string][];
  calls: { at: number; app: string; what: string; fine: boolean }[];
  suggestions: Suggestion[];
  /** `command` is empty when the program is not installed. */
  tunnels: { id: string; name: string; command: string }[];
  /** Program, address, since when. */
  open: [string, string, number] | null;
  own_address: string;
}
export type GatewayStep =
  | { what: "add"; name: string; actions: string[]; conversations: string[] }
  | { what: "remove" | "dismiss"; id: string }
  | { what: "open"; program: string }
  | { what: "close" }
  | { what: "address"; address: string };
export interface GatewayDone { key: string; openapi: string }

let demo: GatewayView = {
  listening: 48211, problem: "", open: null, own_address: "",
  apps: [{ id: "a1", name: "Planning GPT", actions: ["status", "list_conversations", "read_conversation", "suggest"], conversations: ["demo-1"], made: Date.now() - 86_400_000 }],
  actions: [
    ["status", "See whether the AIs are working", false], ["list_conversations", "See the titles of the allowed conversations", false], ["read_conversation", "Read the messages in them", false],
    ["list_waiting", "Read what waits for your answer", false], ["task_board", "Read the whole task board, which all conversations share", false], ["post_note", "Leave a note that the AIs can read", true], ["suggest", "Suggest a message for you to send", true],
  ],
  conversations: [["demo-1", "Parser rewrite"], ["demo-2", "Trip to the coast"]],
  calls: [{ at: Date.now() - 40_000, app: "Planning GPT", what: "suggest", fine: true }, { at: Date.now() - 65_000, app: "Planning GPT", what: "read_conversation", fine: true }],
  suggestions: [{ id: "s1", app: "Planning GPT", conversation: "demo-1", text: "Ask the council to list what is left before the release, with an owner for each item.", at: Date.now() - 40_000 }],
  tunnels: [{ id: "cloudflared", name: "Cloudflare Tunnel", command: "/usr/local/bin/cloudflared tunnel --no-autoupdate --url http://127.0.0.1:48211" }, { id: "tailscale", name: "Tailscale Funnel", command: "" }],
};

// The browser demo has no gateway and opens nothing: the key it shows opens no door.
function demoStep(step: GatewayStep): GatewayDone {
  if (step.what === "add") {
    demo = { ...demo, apps: [...demo.apps, { id: step.name, name: step.name, actions: step.actions, conversations: step.conversations, made: Date.now() }] };
    return { key: "cg_shown-once-in-the-demo", openapi: JSON.stringify({ openapi: "3.1.0", info: { title: "Consilium", version: "1" }, paths: Object.fromEntries(step.actions.map((id) => [`/v1/${id}`, {}])) }, null, 2) };
  }
  if (step.what === "remove") demo = { ...demo, apps: demo.apps.filter((app) => app.id !== step.id) };
  if (step.what === "dismiss") demo = { ...demo, suggestions: demo.suggestions.filter((one) => one.id !== step.id) };
  if (step.what === "open") demo = { ...demo, open: [step.program, "https://made-up-words.trycloudflare.com", Date.now()] };
  if (step.what === "close") demo = { ...demo, open: null };
  if (step.what === "address") demo = { ...demo, own_address: step.address };
  return { key: "", openapi: "" };
}

export const gatewayView = command<object, GatewayView>("gateway_view", () => demo);
export const gatewayStep = command<{ step: GatewayStep }, GatewayDone>("gateway_step", ({ step }) => demoStep(step));
