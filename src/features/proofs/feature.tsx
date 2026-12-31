// Proofs from the chat, checked by the Lean or Coq on this computer (proofs.rs).
import "./proofs.css";
import { later } from "../../later";
import { defineFeature } from "../registry";

const Panel = later(() => import("./Panel").then((module) => module.Panel));

export default defineFeature({
  id: "proofs",
  title: "Check proofs",
  capabilities: [{
    id: "proof_check", title: "Check proofs with Lean or Coq",
    note: "Lets you have a proof from the chat checked by the Lean or Coq that is installed on this computer. You see each proof and allow it once. The AIs are told how to write one that can be checked.",
    pane: "tools", needs: "Lean 4 or Coq on this computer", widens_ai: false,
  }],
  tiles: [{
    id: "proofs", station: "build", order: 60, title: "Check a proof", keywords: "lean coq rocq theorem prover mathematics formal verification", capability: "proof_check", panel: "proofs",
    note: "Has Lean or Coq go through a proof an AI wrote, and says what it proves and what it takes for granted.",
  }],
  panels: { "proofs": Panel },
  demoOpen: { param: "proofs", panel: "proofs" },
});
