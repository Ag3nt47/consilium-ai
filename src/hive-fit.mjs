// Use the scout's OS reserve and the split planner's 2 GiB runtime allowance per host.
// Only free physical memory is reported across the link. Never add shared GPU memory.
function usableWeights({ total_memory_mb: total, available_memory_mb: free }) {
  if (!Number.isSafeInteger(total) || !Number.isSafeInteger(free) || free <= 0 || free > total) return 0;
  const budget = total - Math.max(3072, Math.floor(total / 5));
  return Math.max(0, Math.min(budget, free) - 2048);
}

function connected(link) {
  if (!link.enabled) return new Map();
  return new Map(link.peers.filter((peer) => peer.connected === true && peer.node_id && peer.node_id !== link.node_id)
    .map((peer) => [peer.node_id, peer.name]));
}

const key = (name) => name?.trim().toLowerCase();

/** Estimated weight capacity in MiB. This checks inventories only, never starts a split. */
export async function hiveCapacity(api, machine) {
  try {
    const local = usableWeights(machine);
    if (!local) return 0;
    const tools = await api.localToolInventory();
    if (!tools.some((tool) => tool === "llama-server" || tool === "llama-cli")) return 0;
    const link = await api.linkStatus();
    const peers = connected(link);
    if (!peers.size) return 0;

    // Only count replies correlated to this scan. A cached report or heartbeat is insufficient.
    const request = await api.requestPeerResources();
    if (typeof request !== "string" || !request.trim()) return 0;
    const replies = new Map();
    const deadline = performance.now() + 6000;
    do {
      const reports = await api.peerResources();
      for (const [id, report] of Object.entries(reports)) {
        if (peers.has(id) && report.supports_request_id && report.request_id === request) replies.set(id, report);
      }
      const remaining = deadline - performance.now();
      if (replies.size === peers.size || remaining <= 0) break;
      await new Promise((resolve) => setTimeout(resolve, Math.min(500, remaining)));
    } while (performance.now() < deadline);

    const current = connected(await api.linkStatus());
    const seen = new Set([key(link.name)]);
    let remote = 0;
    for (const [id, report] of replies) {
      if (!current.has(id) || !report.tools?.some((tool) => tool === "rpc-server" || tool === "ggml-rpc-server")) continue;
      const name = key(report.computer) || key(current.get(id));
      const capacity = usableWeights(report);
      if (!name || seen.has(name) || !capacity) continue;
      seen.add(name);
      remote += capacity;
    }
    return remote && Number.isSafeInteger(local + remote) ? local + remote : 0;
  } catch {
    // An unavailable link or inventory must not interfere with the local model scan.
    return 0;
  }
}
