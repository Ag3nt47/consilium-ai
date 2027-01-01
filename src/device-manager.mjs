export function syncDelayed(status) {
  return status.sync_pending > 0 && status.sync_oldest_ms > 10_000;
}

export function deviceMatches(peer, filter, search) {
  if ((filter === "online" || filter === "connected") && !peer.connected) return false;
  if (filter === "offline" && peer.connected) return false;
  if (filter === "queued" && !peer.queued) return false;
  const query = search.trim().toLowerCase();
  return !query || [peer.name, peer.node_id, peer.route, peer.local_interface, ...peer.addrs]
    .some((value) => value?.toLowerCase().includes(query));
}

export function linkSummary(status) {
  const incoming = status.sync_pending ?? 0;
  return {
    online: status.peers.filter((peer) => peer.connected).length,
    outgoing: status.peers.reduce((count, peer) => count + peer.queued, 0),
    incoming,
    delayed: syncDelayed(status),
  };
}
