// Match saved endpoints as well as the active one, so offline devices remain searchable.
export function findDevices(peers, query, filter) {
  const needle = query.trim().toLowerCase();
  return peers.filter((peer) => {
    if (filter === "connected" && !peer.connected) return false;
    if (filter === "offline" && peer.connected) return false;
    if (filter === "queued" && !peer.queued) return false;
    return !needle || [peer.name, peer.node_id, peer.route, peer.local_interface, ...peer.addrs]
      .some((value) => value?.toLowerCase().includes(needle));
  });
}

export function syncDelayed(status) {
  return status.sync_pending > 0 && status.sync_oldest_ms > 10_000;
}

export function deviceRoute(peer) {
  if (!peer.connected) return "Offline";
  return [peer.route, peer.local_interface].filter(Boolean).join(" · ") || "Route unavailable";
}

// Record transitions between observations, never packets, prompts, notes or entire peer objects.
export function linkHistory(history, before, after, time) {
  const changes = [];
  function record(message, peer) {
    changes.push({ time, node: peer?.node_id, name: peer?.name, message });
  }
  if (!!before.error !== !!after.error) {
    record(after.error ? "Incoming connections unavailable" : "Listener error cleared");
  }
  if (syncDelayed(before) !== syncDelayed(after)) {
    record(syncDelayed(after) ? "Incoming chat queue delayed over 10 seconds" : "Incoming chat delay cleared");
  }
  const prior = new Map(before.peers.map((peer) => [peer.node_id, peer]));
  for (const peer of after.peers) {
    const old = prior.get(peer.node_id);
    if (!old) {
      record(peer.connected ? "Paired and connected" : "Paired", peer);
      continue;
    }
    prior.delete(peer.node_id);
    if (old.connected !== peer.connected) {
      record(peer.connected ? "Connected · " + deviceRoute(peer) : "Disconnected", peer);
    } else if (peer.connected && deviceRoute(old) !== deviceRoute(peer)) {
      record("Route changed · " + deviceRoute(old) + " → " + deviceRoute(peer), peer);
    }
    if (old.queued !== peer.queued) {
      record("Outbox · " + old.queued + " → " + peer.queued, peer);
    }
    if (peer.rejected > old.rejected) {
      record("Rejected packets · " + old.rejected + " → " + peer.rejected, peer);
    }
  }
  for (const peer of prior.values()) record("Pairing removed", peer);
  return changes.length ? [...changes, ...history].slice(0, 100) : history;
}
