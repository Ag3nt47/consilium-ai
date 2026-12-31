import type { api, ScoutReport } from "./api";

/** Estimated split weight capacity in MiB, or zero if no fresh split is available. */
export function hiveCapacity(
  client: Pick<typeof api, "localToolInventory" | "linkStatus" | "requestPeerResources" | "peerResources">,
  machine: ScoutReport["machine"],
): Promise<number>;
