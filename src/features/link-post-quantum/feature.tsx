// A post-quantum layer around the sessions of linked computers. The engine's half is link_hybrid.rs.
import { later } from "../../later";
import { onSignal } from "../backend";
import { defineFeature } from "../registry";
import { reportTile } from "../tile-reports";
import { hybridView } from "./api";
import { tileState } from "./peers.mjs";

const HybridPanel = later(() => import("./HybridPanel").then((module) => module.HybridPanel));

export default defineFeature({
  id: "link-post-quantum",
  title: "Post-quantum link",
  capabilities: [{
    id: "link_post_quantum", title: "Post-quantum link", pane: "connections", needs: "a linked computer with this switch on too", widens_ai: false,
    note: "Protects each session between linked computers with a second key from ML-KEM-768 and X25519, so that what is recorded today cannot be read by a quantum computer later. Turn it on on both computers; an older version still connects without it.",
  }],
  tiles: [{
    id: "link-post-quantum", station: "reach", order: 210, title: "Post-quantum link", keywords: "quantum ml-kem kyber encryption linked computers security handshake",
    capability: "link_post_quantum", panel: "link-post-quantum",
    note: "A second key for each session between linked computers, so that what is recorded today cannot be read by a quantum computer later.",
  }],
  panels: { "link-post-quantum": HybridPanel },
  demoOpen: { param: "pqlink", panel: "link-post-quantum" },
  start: () => {
    const look = () => void hybridView().then((view) => reportTile("link-post-quantum", tileState(view))).catch(() => reportTile("link-post-quantum", null));
    look();
    return onSignal("link_post_quantum/changed", look);
  },
});
