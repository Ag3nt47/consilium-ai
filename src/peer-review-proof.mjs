// Match peer_sync.rs::source_parts, including its byte limits on ASCII IDs.
const SOURCE = /^ev:([A-Za-z0-9._-]{1,64})\/[A-Za-z0-9._-]{1,128}$/;

// A saved review needs two different agents even when a peer's custom IDs
// are unknown locally. The native importer checks their eligibility.
export function distinctReviewAgents(sender, reviewer) {
  return sender !== reviewer && [sender, reviewer].every(id =>
    typeof id === "string" && /^\S+$/.test(id) && id !== "human" && id !== "consilium");
}

/** Only the native authenticated peer importer creates this system receipt. The origin must
 * match the source of the exact reviewed item. A held/admitted command has no terminal proof. */
export function peerCloudReviewProof(event) {
  if (event.sender !== "consilium" || event.kind !== "system" || !event.via || typeof event.source_event !== "string") return null;
  const origin = SOURCE.exec(event.source_event)?.[1];
  const prefix = "Peer cloud review outcome: ";
  const line = event.text.split(/\r?\n/, 1)[0];
  if (!origin || !line.startsWith(prefix)) return null;
  let proof;
  try { proof = JSON.parse(line.slice(prefix.length)); } catch { return null; }
  const item = proof?.item;
  if (proof?.completed !== true || typeof proof.invitation !== "string" || !proof.invitation || !item || typeof item.event_id !== "string"
      || SOURCE.exec(item.event_id)?.[1] !== origin
      || !Number.isSafeInteger(item.index) || item.index < 0
      || !distinctReviewAgents(item.sender, proof.reviewer)
      || typeof item.digest !== "string" || !/^[0-9a-f]{64}$/.test(item.digest)
      || typeof proof.quote !== "string" || !proof.quote
      || !["approve", "deny"].includes(proof.action)
      || !(item.kind === "request" || item.kind === "command" && proof.action === "deny")) return null;
  return proof;
}
