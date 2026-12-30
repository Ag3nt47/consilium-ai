import { command } from "../backend";
import type { Api } from "./generate.mjs";

export interface ApiClient { id: string; name: string; base: string; has_key: boolean; made: number; api: Api }
export type ApiStep =
  | { what: "read"; text: string }
  | { what: "add"; name: string; base: string; text: string; key: string }
  | { what: "key"; id: string; key: string }
  | { what: "remove"; id: string }
  | { what: "look" | "send"; id: string; operation: string; given: unknown }
  | { what: "save"; id: string; conversation: string; language: string; code: string };
export interface ApiDone { text: string; status: number; api: Api | null }

const text = { is: "text" } as const, pet = { is: "named", name: "Pet" } as const;
const api: Api = {
  title: "Pet shop", servers: ["https://pets.example.org/v1"], sign: { is: "header", name: "X-Api-Key" },
  types: { Pet: { is: "object", more: null, fields: [{ name: "id", required: true, about: "", kind: text }, { name: "name", required: true, about: "What it is called", kind: text }, { name: "kind", required: false, about: "", kind: { is: "choice", of: ["cat", "dog"] } }] } },
  operations: [
    { id: "listPets", method: "GET", path: "/pets", about: "Lists the pets", params: [{ name: "limit", place: "query", required: false, about: "At most this many", kind: { is: "integer" } }], body: null, answer: { is: "list", of: pet } },
    { id: "addPet", method: "POST", path: "/pets", about: "Adds a pet", params: [], body: { required: true, kind: pet }, answer: pet },
    { id: "getPet", method: "GET", path: "/pets/{petId}", about: "One pet", params: [{ name: "petId", place: "path", required: true, about: "", kind: text }], body: null, answer: pet },
  ],
  left_out: ["POST /photos: it needs a body that is not JSON."],
};
let demo: ApiClient[] = [{ id: "pet-shop", name: "Pet shop", base: api.servers[0], has_key: true, made: Date.now() - 86_400_000, api }];

// The browser demo reads no file and calls nobody. It answers with what the example would say.
function demoStep(step: ApiStep): ApiDone {
  const done = { text: "", status: 0, api: null };
  if (step.what === "read") return { ...done, api };
  if (step.what === "add") demo = [...demo, { id: step.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, ""), name: step.name, base: step.base, has_key: !!step.key, made: Date.now(), api }];
  if (step.what === "key") demo = demo.map((one) => (one.id === step.id ? { ...one, has_key: !!step.key } : one));
  if (step.what === "remove") demo = demo.filter((one) => one.id !== step.id);
  if (step.what === "look") return { ...done, text: `send the call ${step.operation} to the API "Pet shop", signed in with its saved key, with ${JSON.stringify(step.given)}` };
  if (step.what === "send") return { ...done, status: 200, text: JSON.stringify([{ id: "1", name: "An example of the browser demo", kind: "cat" }], null, 2) };
  if (step.what === "save") return { ...done, text: `clients/pet_shop_client.${step.language === "python" ? "py" : "ts"}` };
  return done;
}

export const apiClients = command<object, ApiClient[]>("api_clients_view", () => demo);
export const apiStep = command<{ step: ApiStep }, ApiDone>("api_clients_step", ({ step }) => demoStep(step));
