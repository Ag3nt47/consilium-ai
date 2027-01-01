export function deviceMatches(peer, filter, search) {
  if (filter === "online" && !peer.connected) return false;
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
    delayed: incoming > 0 && (status.sync_oldest_ms ?? 0) > 10_000,
  };
}

// Keep only observed transitions. Status snapshots also carry AI activity and
// project details, which do not belong in the LAN activity log.
export function updateLinkHistory(history, before, after, time) {
  if (!before || before.node_id !== after.node_id || !before.enabled || !after.enabled) return [];
  const changes = [];
  const add = (device, message) => changes.push({ time, device, message });
  const previous = new Map(before.peers.map((peer) => [peer.node_id, peer]));
  for (const peer of after.peers) {
    const old = previous.get(peer.node_id);
    previous.delete(peer.node_id);
    const name = peer.name + " · " + peer.node_id.slice(0, 8);
    if (!old) {
      add(name, peer.connected ? "Paired and connected" : "Paired");
      continue;
    }
    if (peer.connected !== old.connected) {
      add(name, peer.connected ? "Connected" : "Disconnected");
    } else if (peer.connected && (peer.route !== old.route || peer.local_interface !== old.local_interface)) {
      const route = [peer.route, peer.local_interface].filter(Boolean).join(" · ");
      add(name, route ? "Route changed to " + route : "Active route unavailable");
    }
    if (peer.queued !== old.queued) add(name, peer.queued ? peer.queued + " outgoing queued" : "Outbox empty");
    if ((peer.rejected ?? 0) > (old.rejected ?? 0)) add(name, "Packet rejected · " + (peer.last_rejection || "Reason unavailable"));
  }
  for (const peer of previous.values()) add(peer.name + " · " + peer.node_id.slice(0, 8), "Unpaired");
  const delayed = linkSummary(after).delayed;
  if (delayed !== linkSummary(before).delayed) {
    add(after.name, delayed ? "Incoming sync delayed" : "Incoming sync delay cleared");
  }
  return changes.length ? [...changes, ...history].slice(0, 40) : history;
}
