/** What the session with one linked computer has, and what to do about it. `on` is the switch here. */
export function protection(peer, on) {
  if (!peer.connected) return { tone: "off", text: "Not connected", note: "The next connection decides." };
  if (peer.protected) return { tone: "good", text: "Post-quantum", note: "This session has a key from ML-KEM-768 and X25519 as well." };
  return { tone: "info", text: "Ordinary", note: on ? "Sealed and signed as always. The other computer has an older version, or its switch is off." : "Sealed and signed as always." };
}

export function tileState(view) {
  const connected = view.peers.filter((peer) => peer.connected);
  return connected.length ? { kind: "on", text: `${connected.filter((peer) => peer.protected).length} of ${connected.length}` } : null;
}
