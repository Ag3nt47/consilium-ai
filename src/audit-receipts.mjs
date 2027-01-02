import { distinctReviewAgents } from "./peer-review-proof.mjs";

// Compare a snapshot of a shared chat in memory. A pasted receipt is untrusted data.
// It is never written to the journal, passed to an AI or used as approval evidence.
const VERSION = 3;
const NODE = /^[A-Za-z0-9._-]{1,64}$/;
const ID = /^[A-Za-z0-9._-]{1,128}$/;
const HEX = /^[a-f0-9]{64}$/;
const MAX_EVENTS = 4096;
export const MAX_RECEIPT_CHARS = 600_000;
const invalid = () => new Error("Paste a complete Consilium audit receipt.");
const hex = bytes => Array.from(bytes, byte => byte.toString(16).padStart(2, "0")).join("");

async function fingerprint(...fields) {
  if (!globalThis.crypto?.subtle) throw new Error("This window cannot calculate receipt fingerprints.");
  const data = new TextEncoder().encode(JSON.stringify(["consilium-audit-v1", ...fields]));
  return hex(new Uint8Array(await crypto.subtle.digest("SHA-256", data)));
}

// Mirror autocontinue.rs's decision prefixes and withdrawal lines for display only.
// Show the request, keeping the free-form answer out of the log and playback.
export function auditRequestEntries(event) {
  if (event.kind !== "message") return [];
  if (event.sender === "human") {
    const first = event.text.trimStart().split("\n", 1)[0];
    const prefix = /^(approved|denied|response to request):/i.exec(first);
    if (!prefix) return [];
    const text = first.slice(prefix[0].length).trim();
    const decision = prefix[1].toLowerCase();
    return text ? [{ kind: decision === "response to request" ? "response" : decision, text }] : [];
  }
  // Preserve order even when a request is withdrawn and repeated in one reply.
  if (!/(?:request|withdraw):/i.test(event.text)) return [];
  const entries = [];
  for (const line of event.text.split("\n")) {
    const trimmed = line.trim();
    const prefix = /^(request|withdraw):/i.exec(trimmed);
    if (!prefix) continue;
    const text = trimmed.slice(prefix[0].length).trim();
    if (text) entries.push({ kind: prefix[1].toLowerCase() === "request" ? "request" : "withdrawn", text });
  }
  return entries;
}

// Imported messages omit some executable directives, so use the shared text on both sides.
// Proof notes are deliberately rewritten on import. Compare their shared fields below.
function recordType(event, received, version) {
  if (event.kind === "message") {
    // Earlier receipts used ID-only anchors for answers, withdrawals and mixed case.
    // Preserve that classification when reading them to avoid false changes.
    const requestEntry = version >= 3 ? auditRequestEntries(event).length > 0
      : event.sender === "human" && /^(Approved|Denied):/.test(event.text.trimStart());
    const audit = requestEntry || /^\s*(?:REQUEST|ADD_AI):[ \t]*\S/im.test(event.text);
    return audit ? "message" : "anchor";
  }
  if (event.kind !== "system" || event.sender !== "consilium") return null;
  if (event.text.startsWith(received ? "Peer cloud review outcome: " : "Cloud review outcome: ")) {
    try {
      const proof = JSON.parse(event.text.split("\n", 1)[0].replace(/^[^:]*: /, ""));
      if (proof?.completed === true && ["approve", "deny"].includes(proof.action)) return "review";
    } catch { return null; }
  }
  if (event.text.startsWith(received ? "Auto-continue: the peer auto-approved" : "Auto-continue: auto-approved")
      && event.text.includes(received ? "\nPeer auto-approval request refs: " : "\nAuto-approval request refs: ")) return "approval";
  return null;
}

// A legacy linked import can have a computer name in via but no source_event.
// Native phone messages also use via. The local listener records their route
// (Engine::send_signal_message and messenger::deliver). Never hash the route.
function localPhoneMessage(event) {
  return event.kind === "message" && event.sender === "human"
    && ["Signal", "Telegram", "Discord", "Matrix"].includes(event.via)
    && typeof event.signal_group === "string" && event.signal_group.trim().length > 0;
}

function records({ events, conversation, local, peer }, received, version) {
  if (!conversation || !NODE.test(local) || !NODE.test(peer) || peer === local) throw new Error("Select a linked computer.");
  const prefix = `ev:${received ? peer : local}/`;
  const found = new Map();
  for (const event of events) {
    if (event.conversation !== conversation) continue;
    const canonical = event.source_event?.startsWith(prefix);
    // History repair may restore our own message under a new journal ID. Compare its
    // original identity, but never treat imported proof notes as local decisions.
    if (received) {
      if (!event.via || !canonical) continue;
    } else if (event.source_event != null) {
      if (!canonical || event.kind !== "message") continue;
    } else if (event.via != null && !localPhoneMessage(event)) continue;
    const type = recordType(event, received, version);
    if (!type) continue;
    const id = canonical ? event.source_event.slice(prefix.length) : event.id;
    if (!ID.test(id) || found.has(id)) throw new Error("A source event has an invalid or repeated identity.");
    found.set(id, { id, type, event });
    if (found.size > MAX_EVENTS) throw new Error("This chat exceeds the 4,096-record comparison limit.");
  }
  return Array.from(found.values());
}

// peer_sync.rs rewrites request references with the source node and adds a
// quote for cloud reviews. Compare the same fields on both sides, in order.
// Never interpret a pasted receipt as a local or imported approval.
function proofFields(type, event, received, origin) {
  const bad = () => new Error("An audit note has incomplete or inconsistent proof details.");
  const prefix = `ev:${origin}/`;
  const source = raw => {
    if (typeof raw !== "string" || (received && !raw.startsWith(prefix))) throw bad();
    const id = received ? raw.slice(prefix.length) : raw;
    if (!ID.test(id)) throw bad();
    return id;
  };
  const index = value => Number.isSafeInteger(value) && value >= 0;
  if (type === "approval") {
    const label = received ? "Peer auto-approval request refs: " : "Auto-approval request refs: ";
    const line = event.text.split("\n").find(line => line.startsWith(label));
    let refs;
    try { refs = JSON.parse(line.slice(label.length)); } catch { throw bad(); }
    if (!Array.isArray(refs) || !refs.length || refs.length > 1024) throw bad();
    return refs.map(ref => {
      if (!Array.isArray(ref) || ref.length !== 2 || !index(ref[1])) throw bad();
      return [source(ref[0]), ref[1]];
    });
  }
  const proof = JSON.parse(event.text.split("\n", 1)[0].replace(/^[^:]*: /, ""));
  const item = proof.item;
  if (!item || !index(item.index) || !["request", "command"].includes(item.kind)
      || (item.kind === "command" && proof.action !== "deny")
      || typeof item.digest !== "string" || !HEX.test(item.digest)
      || !distinctReviewAgents(item.sender, proof.reviewer)
      || typeof proof.invitation !== "string" || !proof.invitation) throw bad();
  return [proof.action, proof.invitation, proof.reviewer, source(item.event_id),
    item.index, item.kind, item.sender, item.digest];
}

async function snapshot(scope, received, salt, version = VERSION) {
  const { local, peer } = scope;
  const rows = records(scope, received, version);
  const direction = version === 1 ? "direction" : `direction-v${version}`;
  const pair = await fingerprint(salt, direction, received ? peer : local, received ? local : peer);
  const result = [];
  for (let start = 0; start < rows.length; start += 32) {
    result.push(...await Promise.all(rows.slice(start, start + 32).map(async ({ id, type, event }) => ({
      key: await fingerprint(pair, "id", id),
      value: type === "anchor" ? null : type === "message"
        ? await fingerprint(pair, id, type, event.sender, event.text)
        : version === 1 ? await fingerprint(pair, id, type)
        : await fingerprint(pair, id, type, proofFields(type, event, received, received ? peer : local)),
      seq: event.seq, type,
    }))));
  }
  return { pair, result };
}

export async function createAuditReceipt(scope) {
  const salt = hex(crypto.getRandomValues(new Uint8Array(32)));
  const { pair, result } = await snapshot(scope, true, salt);
  if (!result.length) throw new Error("No records from that computer are loaded in this chat.");
  const rows = result.map(({ key, value }) => [key, value]).sort(([a], [b]) => a.localeCompare(b));
  return JSON.stringify({ version: VERSION, salt, pair, rows });
}

function parseReceipt(text) {
  if (typeof text !== "string" || text.length > MAX_RECEIPT_CHARS) throw invalid();
  let data;
  try { data = JSON.parse(text); } catch { throw invalid(); }
  const digest = value => typeof value === "string" && HEX.test(value);
  if (![1, 2, VERSION].includes(data?.version) || !digest(data.salt) || !digest(data.pair) || !Array.isArray(data.rows)
      || data.rows.length < 1 || data.rows.length > MAX_EVENTS || Object.keys(data).length !== 4) throw invalid();
  const rows = new Map();
  for (const row of data.rows) {
    if (!Array.isArray(row) || row.length !== 2 || !digest(row[0]) || (row[1] !== null && !digest(row[1])) || rows.has(row[0])) throw invalid();
    rows.set(row[0], row[1]);
  }
  return { ...data, rows };
}

export async function compareAuditReceipt(scope, text) {
  const remote = parseReceipt(text);
  const { pair, result } = await snapshot(scope, false, remote.salt, remote.version);
  if (pair !== remote.pair) throw new Error("This receipt is for a different pair or direction.");
  // Mirror-local conversation IDs differ. Require at least one shared source identity.
  if (!result.some(row => remote.rows.has(row.key))) throw new Error("No source IDs overlap. Check the two chats and loaded history.");
  const report = { version: remote.version, matching: 0, proofIds: 0, proofDetails: 0, changed: [], missing: [], onlyThere: 0 };
  for (const { key, value, seq, type } of result) {
    const other = remote.rows.get(key);
    remote.rows.delete(key);
    if (value === null && other == null) continue;
    if (other === undefined) report.missing.push(seq);
    else if (other !== value) report.changed.push(seq);
    else if (type === "message") report.matching++;
    else if (remote.version === 1) report.proofIds++;
    else report.proofDetails++;
  }
  for (const value of remote.rows.values()) if (value !== null) report.onlyThere++;
  return report;
}
