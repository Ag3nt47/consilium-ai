/** Only the native authenticated peer importer creates this system receipt. The origin must
 * match the source of the exact reviewed item. A held/admitted command has no terminal proof. */
export function peerCloudReviewProof(event) {
  if (event.sender !== "consilium" || event.kind !== "system" || !event.via) return null;
  const origin = /^ev:([^/]+)\/[^/]+$/.exec(event.source_event ?? "")?.[1];
  const prefix = "Peer cloud review outcome: ";
  const line = event.text.split(/\r?\n/, 1)[0];
  if (!origin || !line.startsWith(prefix)) return null;
  let proof;
  try { proof = JSON.parse(line.slice(prefix.length)); } catch { return null; }
  const item = proof?.item;
  if (proof?.completed !== true || typeof proof.invitation !== "string" || !proof.invitation || !item || typeof item.event_id !== "string"
      || /^ev:([^/]+)\/[^/]+$/.exec(item.event_id)?.[1] !== origin
      || !Number.isSafeInteger(item.index) || item.index < 0
      || typeof item.sender !== "string" || !item.sender || ["human", "consilium"].includes(item.sender)
      || typeof item.digest !== "string" || !/^[0-9a-f]{64}$/.test(item.digest)
      || typeof proof.reviewer !== "string" || !proof.reviewer || typeof proof.quote !== "string" || !proof.quote
      || !["approve", "deny"].includes(proof.action)
      || !(item.kind === "request" || item.kind === "command" && proof.action === "deny")) return null;
  return proof;
}
