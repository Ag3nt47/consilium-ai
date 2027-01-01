import { open } from "@tauri-apps/plugin-dialog";
import { IN_APP } from "../../api";
import { command } from "../backend";
import type { Checked, Pack } from "./packs.mjs";
import type { Inventory } from "./npm-audit.mjs";

export interface View { packs: Pack[]; fingerprint: string | null; project: string | null; why_not: string | null }

// Invented for the browser demo.
const FINGERPRINT = "5d1f0c7a9be24836".repeat(4);
let demo: Pack[] = [{ id: "202612281430-9a41c07e", project: "lantern", commit: "4f1c9a7be2d05c", created_ms: Date.now() - 86_400_000, files: 11, findings: { serious: 1, warning: 4 } }];

export const packView = command<{ conversation: string | null }, View>("evidence_pack_view", () => ({ packs: demo, fingerprint: demo.length ? FINGERPRINT : null, project: "/home/you/lantern", why_not: null }));
export const makePack = command<{ conversation: string }, string>("evidence_pack_make", () => {
  const id = `demo-${demo.length + 1}`;
  demo = [{ id, project: "lantern", commit: "91be03d2aa417e", created_ms: Date.now(), files: 11, findings: { warning: 2 } }, ...demo];
  return id;
});
export const checkPack = command<{ id?: string; folder?: string }, Checked>("evidence_pack_check", ({ id }) => ({ good: true, faults: [], signer: FINGERPRINT, ours: !!id, project: "lantern", created_ms: Date.now() - 86_400_000 }));
export const npmInventory = command<{ id: string }, Inventory>("evidence_pack_npm_inventory", () => ({ packages: [["lantern-demo", "1.0.0"]], other: 1, omitted: 0 }));
export const copyPack = command<{ id: string; folder: string }, string>("evidence_pack_copy", () => { throw new Error("The demo writes no files."); });
export const removePack = command<{ id: string }, void>("evidence_pack_remove", ({ id }) => { demo = demo.filter((pack) => pack.id !== id); });

/** A folder the person picks, or null. The browser demo has no folders, so it names one. */
export async function pickFolder(title: string): Promise<string | null> {
  if (!IN_APP) return "/media/you/usb";
  const chosen = await open({ directory: true, multiple: false, title });
  return typeof chosen === "string" ? chosen : null;
}
