import { command } from "../backend";

export interface VaultRow { kind: string; name: string; note: string; added: number; changed: number }
export interface VaultView {
  state: "none" | "open" | "locked" | "damaged";
  how: "" | "system" | "passphrase";
  /** What this computer's credential store is called. */
  system: string;
  detail: string;
  provider_keys: boolean;
  plain_keys: number;
  entries: VaultRow[];
}
/** One thing the person does here (`Step` in vault/mod.rs). */
export type VaultStep =
  | { what: "create" | "protect" | "unlock"; passphrase: string | null }
  | { what: "lock" | "start_over" }
  | { what: "put"; name: string; note: string; value: string }
  | { what: "remove"; kind: string; name: string }
  | { what: "move_keys"; into: boolean };

// The demo keeps names only, like the panel: what is typed is dropped at once.
const day = 86_400_000;
let demo: VaultView = {
  state: "open", how: "system", system: "this desktop's keyring", detail: "", provider_keys: false, plain_keys: 2,
  entries: [
    { kind: "own", name: "Deploy token", note: "Staging server only", added: Date.now() - 9 * day, changed: Date.now() - 2 * day },
    { kind: "own", name: "Test database", note: "", added: Date.now() - 4 * day, changed: Date.now() - 4 * day },
    { kind: "bridge", name: "telegram", note: "", added: Date.now() - day, changed: Date.now() - day },
  ],
};
if (typeof location !== "undefined" && new URLSearchParams(location.search).get("vaultstate") === "new") demo = { ...demo, state: "none", how: "", entries: [] };

function demoStep(step: VaultStep): VaultView {
  const others = (kind: string, name: string) => demo.entries.filter((row) => row.kind !== kind || row.name !== name);
  if (step.what === "create") demo = { ...demo, state: "open", how: step.passphrase === null ? "system" : "passphrase", entries: [] };
  if (step.what === "protect") demo = { ...demo, how: step.passphrase === null ? "system" : "passphrase" };
  if (step.what === "lock") demo = { ...demo, state: "locked", detail: "The secrets vault is locked. Open it in Consilium's Secrets vault." };
  if (step.what === "unlock") demo = { ...demo, state: "open", detail: "" };
  if (step.what === "start_over") demo = { ...demo, state: "none", how: "", entries: [], provider_keys: false };
  if (step.what === "remove") demo = { ...demo, entries: others(step.kind, step.name) };
  if (step.what === "put") demo = { ...demo, entries: [...others("own", step.name), { kind: "own", name: step.name, note: step.note, added: Date.now(), changed: Date.now() }] };
  if (step.what === "move_keys") demo = { ...demo, provider_keys: step.into, plain_keys: step.into ? 0 : 2 };
  return demo;
}

export const vaultView = command<object, VaultView>("vault_view", () => demo);
export const vaultStep = command<{ step: VaultStep }, VaultView>("vault_step", ({ step }) => demoStep(step));
