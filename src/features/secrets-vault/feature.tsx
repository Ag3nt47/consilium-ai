// The secrets vault: keys and passwords sealed on this computer (vault/mod.rs), and the way an AI
// may ask to use one in a single command without ever seeing it (vault/release.rs).
import { later } from "../../later";
import { onSignal } from "../backend";
import { capabilityOn } from "../capabilities";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { vaultView } from "./api";

const VaultPanel = later(() => import("./VaultPanel").then((module) => module.VaultPanel));

async function report() {
  if (!capabilityOn("secrets_vault")) return reportTile("secrets-vault", null);
  const view = await vaultView().catch(() => null);
  if (!view) return;
  reportTile("secrets-vault", view.state === "none" ? { kind: "needs", text: "Set up" } : view.state === "open" ? { kind: "on", text: `${view.entries.length} kept` }
    : { kind: "needs", text: view.state === "locked" ? "Locked" : "Damaged" });
}

export default defineFeature({
  id: "secrets-vault",
  title: "Secrets vault",
  capabilities: [
    {
      id: "secrets_vault", title: "Keep secrets in an encrypted vault", pane: "access", needs: "", widens_ai: false,
      note: "Keys and passwords are sealed in one encrypted file. Your system's own credential store holds the key to it, or a passphrase only you know.",
    },
    {
      id: "vault_release", title: "Let an AI ask to use a secret", pane: "access", needs: "a secret of yours in the vault", widens_ai: true,
      note: "An AI may ask by name to run one exact command with one of your secrets. You approve each use, and no AI sees the value.",
    },
  ],
  tiles: [{
    id: "secrets-vault", station: "guard", order: 60, title: "Secrets vault", keywords: "password key token credential keychain keyring encrypted passphrase api",
    capability: "secrets_vault", panel: "secrets-vault",
    note: "Keys and passwords, encrypted on this computer. An AI may ask to use one in a single command, and never sees it.",
  }, {
    id: "vault-release", station: "guard", order: 61, title: "Secrets an AI may ask for", keywords: "password token use-secret approve once",
    capability: "vault_release", panel: "secrets-vault",
    note: "An AI asks by name to run one command with a secret of yours. You approve each use, and it never sees the value.",
  }],
  panels: { "secrets-vault": VaultPanel },
  demoOpen: { param: "vault", panel: "secrets-vault" },
  start() {
    void report();
    const stops = [onSignal("secrets-vault/*", () => void report()), onSignal("features", () => void report())];
    return () => stops.forEach((stop) => stop());
  },
});
