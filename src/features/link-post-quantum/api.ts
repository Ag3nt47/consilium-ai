import { command } from "../backend";

export interface Peer { node_id: string; name: string; connected: boolean; protected: boolean }
export interface View { link_on: boolean; peers: Peer[] }

export const hybridView = command<object, View>("link_hybrid_view", () => ({ link_on: true, peers: [
  { node_id: "node-demo-a", name: "Studio PC", connected: true, protected: true },
  { node_id: "node-demo-b", name: "Old laptop", connected: true, protected: false },
  { node_id: "node-demo-c", name: "Attic server", connected: false, protected: false },
] }));
