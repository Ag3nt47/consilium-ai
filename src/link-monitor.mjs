import { deviceMatches, syncDelayed } from "./device-manager.mjs";

// Match saved endpoints as well as the active one, so offline devices remain searchable.
export function findDevices(peers, query, filter) {
  return peers.filter((peer) => deviceMatches(peer, filter, query));
}

export { syncDelayed };

export function deviceRoute(peer) {
  if (!peer.connected) return "Offline";
  return [peer.route, peer.local_interface].filter(Boolean).join(" · ") || "Route unavailable";
}

// Record transitions between observations, never packets, prompts, notes or entire peer objects.
export function linkHistory(history, before, after, time) {
  if (!before || before.node_id !== after.node_id || before.enabled === false || after.enabled === false) return [];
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
    if ((peer.rejected ?? 0) > (old.rejected ?? 0)) {
      record("Rejected packets · " + (old.rejected ?? 0) + " → " + peer.rejected, peer);
    }
  }
  for (const peer of prior.values()) record("Pairing removed", peer);
  return changes.length ? [...changes, ...history].slice(0, 100) : history;
}
